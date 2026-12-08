use crate::models::{AccountProfile, CliDetectionStatus, HandoffPacket, PlatformKind};
use std::path::Path;
use std::process::Stdio;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::time::{timeout, Duration};

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

/// Quét kiểm tra xem máy tính hiện tại đã cài sẵn các công cụ CLI chính hãng nào.
pub fn detect_installed_clis() -> Vec<CliDetectionStatus> {
    let targets = [
        (PlatformKind::Antigravity, "agy"),
        (PlatformKind::Claude, "claude"),
        (PlatformKind::Gemini, "gemini"),
        (PlatformKind::ChatGpt, "codex"),
    ];

    targets
        .into_iter()
        .map(|(platform, cmd_name)| {
            let resolved = resolve_command_on_windows(cmd_name);
            CliDetectionStatus {
                platform,
                command: cmd_name.to_string(),
                installed: resolved.is_some(),
                resolved_path: resolved,
            }
        })
        .collect()
}

fn resolve_command_on_windows(cmd_name: &str) -> Option<String> {
    // PATH của app là bản chụp lúc mở: CLI vừa cài chỉ thấy được qua PATH mới trong registry
    where_exe(cmd_name, None).or_else(|| where_exe(cmd_name, Some(&registry_path()?)))
}

pub(crate) fn hidden_command(program: &str) -> std::process::Command {
    #[allow(unused_mut)]
    let mut cmd = std::process::Command::new(program);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn registry_path() -> Option<String> {
    let output = hidden_command("powershell.exe")
        .args([
            "-NoProfile",
            "-Command",
            "[Console]::OutputEncoding = [Text.Encoding]::UTF8; [Environment]::GetEnvironmentVariable('Path','Machine') + ';' + [Environment]::GetEnvironmentVariable('Path','User')",
        ])
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn where_exe(cmd_name: &str, path: Option<&str>) -> Option<String> {
    let mut cmd = hidden_command("where.exe");
    cmd.arg(cmd_name);
    if let Some(path) = path {
        cmd.env("PATH", path);
    }
    let output = cmd.output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    // npm tạo cả file không đuôi (shell script) lẫn .cmd; chỉ .exe/.cmd/.bat chạy được trên Windows
    let found: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let with_ext = |exts: &[&str]| {
        found
            .iter()
            .find(|p| exts.iter().any(|e| p.to_lowercase().ends_with(e)))
            .map(|p| p.to_string())
    };
    with_ext(&[".exe"]).or_else(|| with_ext(&[".cmd", ".bat"]))
}

/// Gói winget chính hãng của từng lệnh; lệnh ngoài danh sách thì không tự cài.
fn winget_id(cli: &str) -> Option<&'static str> {
    match cli {
        "claude" => Some("Anthropic.ClaudeCode"),
        "codex" => Some("OpenAI.Codex"),
        "agy" => Some("Google.AntigravityCLI"),
        _ => None,
    }
}

fn missing_cli_message(cli: &str) -> String {
    if cli == "gemini" {
        "Gemini CLI đã ngừng nhận tài khoản Google cá nhân (từ 18/06/2026). Bấm 'Đổi sang Web', hoặc dùng thẻ Antigravity.".into()
    } else {
        format!("Máy chưa cài `{cli}` và phần mềm không biết gói cài của lệnh này. Bấm 'Đổi sang Web', hoặc tự cài rồi mở lại phần mềm.")
    }
}

/// Kịch bản PowerShell của cửa sổ đăng nhập. Không dùng dấu nháy kép vì còn đi qua `cmd /C start`.
fn login_script(account: &AccountProfile, cli: &str, resolved: Option<&str>) -> Result<String, String> {
    let label = account.label.replace(['\'', '"'], "");
    let dir = account.profile_dir.replace('\'', "''");
    let run = match resolved {
        // Gọi đúng file .exe/.cmd: gõ tên trần, PowerShell chọn .ps1 và có thể bị chính sách chặn
        Some(path) => format!("& '{}'", path.replace('\'', "''")),
        None => {
            let id = winget_id(cli).ok_or_else(|| missing_cli_message(cli))?;
            format!(
                "Write-Host 'Máy chưa có `{cli}`. Đang cài {id} bằng winget (đóng cửa sổ này nếu muốn huỷ)...' -ForegroundColor Yellow; \
                 winget install --id {id} -e --source winget; \
                 $env:Path = [Environment]::GetEnvironmentVariable('Path','Machine') + ';' + [Environment]::GetEnvironmentVariable('Path','User'); \
                 $cli = (Get-Command {cli} -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1).Source; \
                 if ($cli) {{ & $cli }} else {{ Write-Host 'Chưa cài được `{cli}`, xem thông báo phía trên.' -ForegroundColor Red }}"
            )
        }
    };

    Ok(format!(
        "$Host.UI.RawUI.WindowTitle = 'Đăng nhập cô lập: {label}'; \
         $env:CLAUDE_CONFIG_DIR = '{dir}'; \
         $env:GEMINI_CLI_HOME = '{dir}'; \
         $env:CODEX_HOME = '{dir}'; \
         $env:AGY_PROFILE_DIR = '{dir}'; \
         Write-Host '=== HỒ SƠ CÔ LẬP: {label} ===' -ForegroundColor Cyan; \
         Write-Host 'Thư mục lưu phiên đăng nhập riêng: {dir}' -ForegroundColor DarkGray; \
         {run}"
    ))
}

/// Mở cửa sổ PowerShell riêng biệt với thư mục cấu hình cô lập để người dùng đăng nhập 1 lần cho tài khoản CLI đó.
pub fn open_isolated_cli_login_terminal(account: &AccountProfile) -> Result<(), String> {
    std::fs::create_dir_all(&account.profile_dir).map_err(|e| e.to_string())?;
    let cli = if account.cli_command.trim().is_empty() {
        account.platform.default_cli()
    } else {
        account.cli_command.as_str()
    };

    if cli.is_empty() {
        return Err("Nền tảng này sử dụng Ngăn Web Cô Lập, hãy bấm 'Mở Ngăn Web Đăng Nhập'.".into());
    }

    // Thiếu CLI thì chính cửa sổ này cài rồi đăng nhập luôn
    let script = login_script(account, cli, resolve_command_on_windows(cli).as_deref())?;

    std::process::Command::new("cmd.exe")
        .args(["/C", "start", "powershell.exe", "-NoExit", "-Command", &script])
        .spawn()
        .map_err(|e| format!("Không thể mở cửa sổ đăng nhập CLI: {e}"))?;

    Ok(())
}

/// Thực thi ngầm 1 đầu việc qua CLI chính hãng với thư mục hồ sơ cô lập (không mở cửa sổ đen gây phiền).
pub async fn execute_cli_task(
    account: &AccountProfile,
    workspace_dir: &Path,
    full_prompt: &str,
    allow_commands: bool,
    cancelled: impl std::future::Future<Output = ()>,
) -> Result<HandoffPacket, String> {
    std::fs::create_dir_all(&account.profile_dir).map_err(|e| e.to_string())?;
    let cli_name = if account.cli_command.trim().is_empty() {
        account.platform.default_cli()
    } else {
        account.cli_command.trim()
    };

    if cli_name.is_empty() {
        return Err("Tài khoản này chưa cấu hình lệnh CLI".into());
    }

    let resolved = resolve_command_on_windows(cli_name)
        .ok_or_else(|| format!("Chưa cài công cụ CLI `{cli_name}` trên máy (program not found)"))?;

    // Trên Windows các CLI cài qua npm thường là file .cmd, gọi qua cmd.exe /C đảm bảo tương thích 100%
    let is_batch = resolved.to_lowercase().ends_with(".cmd") || resolved.to_lowercase().ends_with(".bat");
    let mut cmd = if is_batch {
        let mut c = Command::new("cmd.exe");
        c.args(["/D", "/C"]).arg(&resolved);
        c
    } else {
        Command::new(&resolved)
    };

    // Bước dựng video...: AI tự chạy lệnh không hỏi (chỉ Claude và Antigravity có cờ này)
    let skip_permissions = allow_commands
        && matches!(account.platform, PlatformKind::Claude | PlatformKind::Antigravity);
    if skip_permissions {
        cmd.arg("--dangerously-skip-permissions");
    }

    // Prompt đi qua stdin: qua cmd.exe, tham số bị cắt ở dòng đầu và có thể bị chèn lệnh
    let use_stdin = match account.platform {
        PlatformKind::Claude => {
            cmd.arg("-p");
            true
        }
        PlatformKind::Gemini => true,
        PlatformKind::ChatGpt => {
            cmd.args(["exec", "-"]);
            true
        }
        _ => {
            if is_batch {
                return Err(format!("CLI `{cli_name}` là file .cmd, chưa truyền prompt an toàn được"));
            }
            cmd.arg("-p").arg(full_prompt);
            false
        }
    };

    cmd.current_dir(workspace_dir)
        .env("CLAUDE_CONFIG_DIR", &account.profile_dir)
        .env("GEMINI_CLI_HOME", &account.profile_dir)
        .env("CODEX_HOME", &account.profile_dir)
        .env("AGY_PROFILE_DIR", &account.profile_dir)
        .stdin(if use_stdin { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    #[cfg(target_os = "windows")]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Không chạy được CLI `{cli_name}`: {e}"))?;
    let pid = child.id();
    if let Some(mut stdin) = child.stdin.take() {
        let prompt = full_prompt.to_string();
        tokio::spawn(async move {
            let _ = stdin.write_all(prompt.as_bytes()).await;
        });
    }

    let output_fut = child.wait_with_output();
    tokio::pin!(output_fut);
    tokio::pin!(cancelled);
    let limit_secs: u64 = if allow_commands { 1800 } else { 240 };
    let finished = tokio::select! {
        result = timeout(Duration::from_secs(limit_secs), &mut output_fut) => {
            result.map_err(|_| format!("Timeout: Quá thời gian chờ {limit_secs} giây từ CLI"))
        }
        _ = &mut cancelled => Err("Phiên chạy đã bị dừng".to_string()),
    };
    let output = match finished {
        Ok(result) => result.map_err(|e| format!("Không chạy được CLI `{cli_name}`: {e}"))?,
        Err(reason) => {
            // Diệt cả cây tiến trình (cmd.exe -> node) khi tiến trình cha còn sống
            if let Some(pid) = pid {
                let mut kill = Command::new("taskkill.exe");
                kill.args(["/T", "/F", "/PID", &pid.to_string()]);
                #[cfg(target_os = "windows")]
                kill.creation_flags(CREATE_NO_WINDOW);
                let _ = kill.status().await;
            }
            return Err(reason);
        }
    };

    let stdout_str = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr_str = String::from_utf8_lossy(&output.stderr).trim().to_string();

    if !output.status.success() {
        let combined = if stderr_str.is_empty() {
            stdout_str
        } else {
            format!("{stderr_str}\n{stdout_str}")
        };
        return Err(combined);
    }

    if stdout_str.is_empty() {
        return Err("CLI trả về kết quả rỗng".into());
    }

    Ok(parse_handoff_from_text(&stdout_str))
}

/// Trích xuất JSON Handoff nếu AI trả về chuẩn JSON, hoặc tự động đóng gói văn bản thành HandoffPacket gọn gàng.
pub fn parse_handoff_from_text(raw: &str) -> HandoffPacket {
    let (body, summary) = crate::handoff::split_summary(raw);
    let mut pkt = parse_handoff_body(body);
    if !summary.is_empty() {
        pkt.summary = summary;
    }
    pkt
}

fn parse_handoff_body(raw: &str) -> HandoffPacket {
    if let Some(start) = raw.find('{') {
        if let Some(end) = raw.rfind('}') {
            if end > start {
                if let Ok(pkt) = serde_json::from_str::<HandoffPacket>(&raw[start..=end]) {
                    if !pkt.main_content.is_empty() || !pkt.summary.is_empty() {
                        return pkt;
                    }
                }
            }
        }
    }

    let first_line = raw
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("Hoàn thành bước xử lý")
        .trim_start_matches('#')
        .trim()
        .chars()
        .take(120)
        .collect::<String>();

    HandoffPacket {
        summary: first_line.clone(),
        title_suggestion: first_line,
        style_tags: "pop, modern, cinematic, clear structure".into(),
        main_content: raw.to_string(),
        artifacts: vec![],
    }
}

/// Chế độ Diễn Tập / Chạy Thử Luồng (Dry-Run) giúp kiểm tra quy trình phối hợp 7 AI và diễn tập tự chuyển nick ngay cả khi chưa đăng nhập.
pub async fn simulate_step_execution(
    step_key: &str,
    goal: &str,
    account: &AccountProfile,
    simulate_first_fail: bool,
) -> Result<HandoffPacket, String> {
    tokio::time::sleep(Duration::from_millis(650)).await;

    if simulate_first_fail {
        return Err(format!(
            "Error 429: Tài khoản `{}` chạm giới hạn 5-hour usage limit (Mô phỏng kiểm thử Failover)",
            account.label
        ));
    }

    let pkt = match step_key {
        "concept" => HandoffPacket {
            summary: format!("Đã xây dựng concept tổng thể & mạch cảm xúc cho '{goal}' bằng {}.", account.label),
            title_suggestion: format!("Khát Vọng Bứt Phá — {goal}"),
            style_tags: "Modern Electronic Pop, Anthemic Synth, Driving Drum Beat, Uplifting, 124 BPM".into(),
            main_content: format!(
                "# Bản Concept Dự Án: {goal}\n\n- **Thực hiện bởi:** {}\n- **Tone chủ đạo:** Năng lượng cao, truyền cảm hứng, hiện đại.\n- **Cấu trúc:** Intro nhẹ (8s) -> Verse 1 dồn nhịp -> Chorus bùng nổ -> Bridge lắng đọng -> Final Chorus.",
                account.label
            ),
            artifacts: vec![],
        },
        "lyrics_style" => HandoffPacket {
            summary: format!("Đã sáng tác lời bài hát chuẩn cấu trúc Suno & thẻ phối khí bởi {}.", account.label),
            title_suggestion: format!("Đường Tới Đỉnh Cao ({goal})"),
            style_tags: "Anthemic Synth-Pop, Energetic Male/Female Vocal, Crisp Percussion, Cinematic Drop, 124 BPM".into(),
            main_content: format!(
                "[Intro]\n(Nhịp synth điện tử mở dần...)\n\n[Verse 1]\nBước qua màn đêm cùng mục tiêu: {goal}\nTừng nhịp tim đập nhanh không lùi bước\nÁnh sáng phía trước đang dần mở lối\n\n[Chorus]\nBứt phá giới hạn ngay hôm nay!\nĐốt cháy khát khao trong từng giây\nKhông gì ngăn nổi bước chân ta tiến lên!\n\n[Outro]\n(Giai điệu vang vọng kết thúc mạnh mẽ)"
            ),
            artifacts: vec![],
        },
        "web_player" => HandoffPacket {
            summary: format!("Đã dựng trang Web phát nhạc HTML5 hoàn chỉnh bởi {}.", account.label),
            title_suggestion: format!("Web Player — {goal}"),
            style_tags: "HTML5 Audio, Glassmorphism Dark UI, Responsive".into(),
            main_content: format!(
                "<!doctype html>\n<html lang=\"vi\">\n<head><meta charset=\"utf-8\"><title>{goal} — AI Music Player</title>\n<style>body{{font-family:'Segoe UI',sans-serif;background:#0f172a;color:#f8fafc;display:grid;place-items:center;min-height:100vh;margin:0}}.card{{background:#1e293b;padding:32px;border-radius:18px;max-width:540px;box-shadow:0 20px 50px rgba(0,0,0,.45)}}h1{{margin-top:0;color:#34d399}}audio{{width:100%;margin:18px 0}}pre{{background:#0b1120;padding:16px;border-radius:10px;white-space:pre-wrap;line-height:1.6}}</style></head>\n<body><div class=\"card\"><h1>{goal}</h1><p>Được sản xuất tự động bởi đội ngũ AI Team Hub ({})</p><audio controls src=\"./track.mp3\"></audio><pre>[Verse 1]\nBước qua màn đêm...\n\n[Chorus]\nBứt phá giới hạn ngay hôm nay!</pre></div></body></html>",
                account.label
            ),
            artifacts: vec![],
        },
        _ => HandoffPacket {
            summary: format!("Hoàn tất bước `{step_key}` cho '{goal}' qua tài khoản `{}`.", account.label),
            title_suggestion: format!("Kết quả {step_key} — {goal}"),
            style_tags: "structured-handoff, verified".into(),
            main_content: format!(
                "# Kết Quả Công Việc: {step_key}\n\n- **Mục tiêu:** {goal}\n- **Tài khoản thực thi:** {}\n- **Nội dung bàn giao:** Đã phân tích, xử lý đầy đủ các tiêu chí và kiểm tra chéo an toàn.",
                account.label
            ),
            artifacts: vec![],
        },
    };

    Ok(pkt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::ConnectionMode;

    #[test]
    fn login_script_installs_only_known_missing_clis() {
        let account = AccountProfile {
            id: "a".into(),
            label: "Nick 'chính'".into(),
            account_hint: "test".into(),
            platform: PlatformKind::Claude,
            mode: ConnectionMode::Cli,
            cli_command: "claude".into(),
            web_url: String::new(),
            profile_dir: "C:\\temp".into(),
            priority: 1,
            enabled: true,
            cooldown_until: None,
            last_error: None,
        };

        let missing = login_script(&account, "claude", None).unwrap();
        assert!(missing.contains("winget install --id Anthropic.ClaudeCode"));
        assert!(!missing.contains('"'));

        let installed = login_script(&account, "claude", Some("C:\\bin\\claude.exe")).unwrap();
        assert!(installed.contains("& 'C:\\bin\\claude.exe'"));
        assert!(!installed.contains("winget"));

        assert!(login_script(&account, "gemini", None).is_err());
        assert!(login_script(&account, "lenh-la", None).is_err());
    }
}
