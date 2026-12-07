use crate::models::AccountProfile;
use std::path::PathBuf;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};
use url::Url;

pub fn window_label_for_account(account_id: &str) -> String {
    let clean: String = account_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("acct_{clean}")
}

/// Đánh thức ngăn WebView2 cô lập Cookie riêng cho đúng tài khoản được chọn.
/// Bình thường không mở để tốn 0 MB RAM; chỉ mở khi đăng nhập 1 lần hoặc khi tới lượt công việc cần dùng.
pub fn wake_isolated_webview(
    app: &AppHandle,
    account: &AccountProfile,
    context_note: Option<&str>,
) -> Result<String, String> {
    let label = window_label_for_account(&account.id);

    if let Some(existing) = app.get_webview_window(&label) {
        let _ = existing.show();
        let _ = existing.unminimize();
        let _ = existing.set_focus();
        return Ok(label);
    }

    let parsed_url = Url::parse(&account.web_url)
        .map_err(|e| format!("URL không hợp lệ `{}`: {e}", account.web_url))?;

    let cookie_vault_dir = PathBuf::from(&account.profile_dir).join("webview2_data");
    std::fs::create_dir_all(&cookie_vault_dir).map_err(|e| e.to_string())?;

    let title = match context_note {
        Some(note) => format!("{} — {} [Ngăn Cookie Cô Lập]", account.label, note),
        None => format!("{} ({}) — [Ngăn Cookie Cô Lập]", account.label, account.account_hint),
    };

    WebviewWindowBuilder::new(app, &label, WebviewUrl::External(parsed_url))
        .title(title)
        .inner_size(1140.0, 790.0)
        .center()
        .data_directory(cookie_vault_dir)
        .build()
        .map_err(|e| format!("Không thể khởi tạo ngăn WebView cô lập: {e}"))?;

    Ok(label)
}

/// Đưa 1 ngăn WebView về chế độ Ngủ Đông (Đóng hoàn toàn tiến trình trình duyệt để trả lại 100% RAM, giữ nguyên Cookie đã đăng nhập).
pub fn hibernate_account_webview(app: &AppHandle, account_id: &str) -> bool {
    let label = window_label_for_account(account_id);
    if let Some(win) = app.get_webview_window(&label) {
        let _ = win.close();
        return true;
    }
    false
}

/// Đưa toàn bộ các ngăn WebView phụ về trạng thái Ngủ Đông ngay lập tức để giải phóng sạch RAM.
pub fn hibernate_all_webviews(app: &AppHandle) -> usize {
    let mut closed = 0usize;
    for (label, win) in app.webview_windows() {
        if label.starts_with("acct_") {
            let _ = win.close();
            closed += 1;
        }
    }
    closed
}

/// Trả về danh sách các ngăn WebView đang thức (đang tiêu thụ RAM).
pub fn list_awake_webview_labels(app: &AppHandle) -> Vec<String> {
    app.webview_windows()
        .keys()
        .filter(|label| label.starts_with("acct_"))
        .cloned()
        .collect()
}
