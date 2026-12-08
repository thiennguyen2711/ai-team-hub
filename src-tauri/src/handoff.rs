//! Bàn giao giữa các bước: lời nhắc gọn, nhật ký công việc và file bàn giao cho Ngăn Web.

use crate::models::{HandoffPacket, TaskNode, TaskStatus, WorkflowRun};
use crate::sandbox::resolve_jailed_path;
use std::path::{Path, PathBuf};

const HANDOFF_MARKER: &str = "--- DỮ LIỆU BÀN GIAO TÓM TẮT TỪ AI BƯỚC TRƯỚC ---";
const REPORT_MARKER: &str = "--- CÁCH BÁO CÁO ---";
const SUMMARY_MARKER: &str = "===TOM-TAT===";
/// Dài hơn mức này thì AI đọc được file chỉ nhận đường dẫn
const INLINE_LIMIT: usize = 3000;

/// Tách phần tự tóm tắt AI viết ở cuối, để nó không lọt vào file kết quả.
pub fn split_summary(raw: &str) -> (&str, String) {
    match raw.rfind(SUMMARY_MARKER) {
        Some(at) if !raw[..at].trim().is_empty() => (
            raw[..at].trim_end(),
            raw[at + SUMMARY_MARKER.len()..]
                .trim()
                .chars()
                .take(600)
                .collect(),
        ),
        _ => (raw, String::new()),
    }
}

fn rel_to_workspace(workspace_dir: &Path, file: &str) -> String {
    let file = Path::new(file);
    // file ghi qua resolve_jailed_path dùng đường dẫn chuẩn hóa (\\?\C:\...)
    let rel = file
        .strip_prefix(workspace_dir)
        .ok()
        .map(Path::to_path_buf)
        .or_else(|| {
            let root = workspace_dir.canonicalize().ok()?;
            file.strip_prefix(root).ok().map(Path::to_path_buf)
        })
        .unwrap_or_else(|| file.to_path_buf());
    rel.to_string_lossy().replace('\\', "/")
}

/// Lời nhắc = việc gốc + nhật ký bước đã xong + dữ liệu của bước liền trước (không lặp lại).
pub fn compose_prompt(
    workspace_dir: &Path,
    task: &TaskNode,
    all_tasks: &[TaskNode],
    upstream: &HandoffPacket,
    can_read_files: bool,
) -> String {
    let payload = &task.prompt_payload;
    let base = ["\n\n--- DỮ LIỆU BÀN GIAO", "\n\n--- CÁCH BÁO CÁO"]
        .iter()
        .filter_map(|marker| payload.find(marker))
        .min()
        .map_or(payload.as_str(), |at| &payload[..at]);

    let mut deps: Vec<&TaskNode> = task
        .depends_on
        .iter()
        .filter_map(|key| all_tasks.iter().find(|t| &t.step_key == key))
        .filter(|t| t.handoff.is_some())
        .collect();
    deps.sort_by_key(|t| t.expects_download);

    let mut parts = vec![base.to_string()];
    if !deps.is_empty() {
        let mut lines = vec![
            HANDOFF_MARKER.to_string(),
            "Nhật ký các bước đã xong (không cần làm lại):".to_string(),
        ];
        for done in all_tasks.iter().filter(|t| t.status == TaskStatus::Done) {
            if let Some(h) = &done.handoff {
                let flat = h.summary.split_whitespace().collect::<Vec<_>>().join(" ");
                let short: String = flat.chars().take(300).collect();
                lines.push(format!("- {}: {short}", done.title));
            }
        }
        if !upstream.title_suggestion.is_empty() {
            lines.push(format!("Tiêu đề gợi ý: {}", upstream.title_suggestion));
        }
        if !upstream.style_tags.is_empty() {
            lines.push(format!("Style: {}", upstream.style_tags));
        }

        let mut seen: Vec<&str> = Vec::new();
        for dep in deps {
            let Some(h) = &dep.handoff else { continue };
            let content = h.main_content.as_str();
            if content.is_empty() || seen.iter().any(|c| c.contains(content)) {
                continue;
            }
            seen.push(content);
            let file = dep.output_files.first().filter(|_| !dep.expects_download);
            match file {
                Some(file) if can_read_files && content.chars().count() > INLINE_LIMIT => {
                    lines.push(format!(
                        "\nKết quả bước \"{}\" nằm trong file {}. Chỉ mở file khi cần chi tiết.",
                        dep.title,
                        rel_to_workspace(workspace_dir, file)
                    ));
                }
                _ => lines.push(format!("\nKết quả bước \"{}\":\n{content}", dep.title)),
            }
        }

        let mut files: Vec<&str> = Vec::new();
        for artifact in &upstream.artifacts {
            if !files.contains(&artifact.as_str()) {
                files.push(artifact);
            }
        }
        if !files.is_empty() {
            lines.push(format!("\nFile đã có trong thư mục dự án: {}", files.join(", ")));
        }
        parts.push(lines.join("\n"));
    }
    if !task.expects_download {
        parts.push(format!(
            "{REPORT_MARKER}\nSau khi làm xong, thêm một dòng {SUMMARY_MARKER} rồi 3-5 dòng tóm tắt: đã làm gì, quyết định chính, bước sau cần biết gì."
        ));
    }
    parts.join("\n\n")
}

pub fn write_journal(run: &WorkflowRun) {
    let workspace_dir = Path::new(&run.workspace_dir);
    let entries: Vec<String> = run
        .tasks
        .iter()
        .filter(|t| matches!(t.status, TaskStatus::Done | TaskStatus::Failed))
        .map(|t| {
            let done = t.status == TaskStatus::Done;
            let note = if done {
                t.handoff.as_ref().map(|h| h.summary.clone())
            } else {
                t.error_note.clone()
            };
            let mut entry = format!(
                "## {}: {}\nTài khoản: {}",
                if done { "Xong" } else { "Lỗi" },
                t.title,
                t.assigned_account_label.as_deref().unwrap_or("chưa giao")
            );
            if let Some(note) = note.filter(|n| !n.is_empty()) {
                entry.push('\n');
                entry.push_str(&note);
            }
            if !t.output_files.is_empty() {
                let files: Vec<String> = t
                    .output_files
                    .iter()
                    .map(|f| rel_to_workspace(workspace_dir, f))
                    .collect();
                entry.push_str(&format!("\nFile: {}", files.join(", ")));
            }
            entry
        })
        .collect();
    if entries.is_empty() {
        return;
    }

    let folder = if run.dry_run { "_dien-tap" } else { "_hub" };
    let written = resolve_jailed_path(workspace_dir, &format!("{folder}/nhat-ky.md")).and_then(|p| {
        let text = format!("# Nhật ký: {}\n\n{}\n", run.goal, entries.join("\n\n"));
        std::fs::write(p, text).map_err(|e| e.to_string())
    });
    if let Err(e) = written {
        eprintln!("Không ghi được nhật ký: {e}");
    }
}

pub fn write_handoff_file(workspace_dir: &Path, task: &TaskNode) -> Result<PathBuf, String> {
    let target = resolve_jailed_path(workspace_dir, &format!("_hub/ban-giao-{}.md", task.step_key))?;
    std::fs::write(&target, &task.prompt_payload)
        .map_err(|e| format!("Không ghi được file bàn giao: {e}"))?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(step_key: &str, deps: &[&str], content: &str, expects_download: bool) -> TaskNode {
        TaskNode {
            id: step_key.into(),
            run_id: "r".into(),
            step_key: step_key.into(),
            title: step_key.into(),
            role_name: String::new(),
            preferred_platforms: Vec::new(),
            depends_on: deps.iter().map(|d| d.to_string()).collect(),
            target_file: None,
            expects_download,
            allow_commands: false,
            collect_downloads: false,
            status: TaskStatus::Done,
            assigned_account_id: None,
            assigned_account_label: None,
            assigned_mode: None,
            prompt_payload: "Việc gốc".into(),
            handoff: Some(HandoffPacket {
                summary: format!("tom tat {step_key}"),
                main_content: content.into(),
                ..Default::default()
            }),
            output_files: vec![format!("C:\\du-an\\{step_key}.md")],
            error_note: None,
            updated_at: String::new(),
        }
    }

    #[test]
    fn summary_is_split_from_the_result() {
        let (body, summary) = split_summary("ket qua\n===TOM-TAT===\nda lam xong");
        assert_eq!((body, summary.as_str()), ("ket qua", "da lam xong"));
        assert_eq!(split_summary("khong co").1, "");
    }

    #[test]
    fn prompt_sends_content_once_and_points_to_long_files() {
        let long = "x".repeat(INLINE_LIMIT + 1);
        let tasks = vec![
            task("loi", &[], &long, false),
            task("nhac", &["loi"], &long, true), // bước Web chuyển tiếp đúng nội dung cũ
            task("web", &["loi", "nhac"], "", false),
        ];
        let upstream = HandoffPacket {
            artifacts: vec!["media/bai.mp3".into()],
            ..Default::default()
        };
        let ws = Path::new("C:\\du-an");

        let inline = compose_prompt(ws, &tasks[2], &tasks, &upstream, false);
        assert_eq!(inline.matches(&long).count(), 1);
        assert!(inline.contains("media/bai.mp3") && inline.contains("tom tat loi"));

        let by_file = compose_prompt(ws, &tasks[2], &tasks, &upstream, true);
        assert!(!by_file.contains(&long) && by_file.contains("file loi.md"));

        // Ghép lại lần nữa (chạy tiếp / đổi tài khoản) không bị chồng dữ liệu
        let mut again = tasks[2].clone();
        again.prompt_payload = inline.clone();
        assert_eq!(compose_prompt(ws, &again, &tasks, &upstream, false), inline);
    }
}
