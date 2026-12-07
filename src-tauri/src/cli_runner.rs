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
    let mut cmd = std::process::Command::new("where.exe");
    cmd.arg(cmd_name);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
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

fn missing_cli_message(platform: PlatformKind, cli: &str) -> String {
    if platform == PlatformKind::Antigravity {
        format!("Máy chưa có lệnh `{cli}`. Hãy cài Antigravity rồi mở lại phần mềm.")
    } else {
        format!("Máy chưa cài `{cli}`. Bấm 'Đổi sang Web' để đăng nhập, hoặc cài CLI rồi mở lại phần mềm.")
    }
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

    // Kiểm tra trước khi mở cửa sổ, tránh báo "đã mở" trong khi lệnh không tồn tại
    let resolved = resolve_command_on_windows(cli)
        .ok_or_else(|| missing_cli_message(account.platform, cli))?;

    let script = format!(
        "$Host.UI.RawUI.WindowTitle = 'Đăng nhập cô lập: {}'; \
         $env:CLAUDE_CONFIG_DIR = '{}'; \
         $env:GEMINI_CLI_HOME = '{}'; \
         $env:CODEX_HOME = '{}'; \
         $env:AGY_PROFILE_DIR = '{}'; \
         Write-Host '=== HỒ SƠ CÔ LẬP: {} ===' -ForegroundColor Cyan; \
         Write-Host 'Thư mục lưu phiên đăng nhập riêng: {}' -ForegroundColor DarkGray; \
         Write-Host 'Đang khởi chạy lệnh `{}` để bạn đăng nhập tài khoản...' -ForegroundColor Green; \
         & '{}'",
        account.label.replace('\'', ""),
        account.profile_dir,
        account.profile_dir,
        account.profile_dir,
        account.profile_dir,
        account.label.replace('\'', ""),
        account.profile_dir,
        cli,
        // Gọi đúng file .exe/.cmd: gõ tên trần, PowerShell chọn .ps1 và có thể bị chính sách chặn
        resolved.replace('\'', "''")
    );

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
    let finished = tokio::select! {
        result = timeout(Duration::from_secs(240), &mut output_fut) => {
            result.map_err(|_| "Timeout: Quá thời gian chờ 240 giây từ CLI")
        }
        _ = &mut cancelled => Err("Phiên chạy đã bị dừng"),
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
            return Err(reason.into());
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
