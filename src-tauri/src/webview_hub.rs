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

/// Script tự dán lời nhắc vào ô chat rồi bấm Gửi. Chỉ chạy 1 lần cho mỗi bước (đánh dấu bằng __KEY__).
/// Gửi xong thì gắn `#hub-sent-<KEY>` vào URL để app biết; DL = true thì chờ ảnh/file mới hiện ra và tự bấm Tải xuống.
const AUTO_SEND_JS: &str = r#"(function(){
  var KEY = __KEY__, TEXT = __TEXT__, DL = __DL__;
  function mark(){
    if (location.hash !== '#hub-sent-' + KEY)
      history.replaceState(history.state, '', location.pathname + location.search + '#hub-sent-' + KEY);
  }
  if (window.__hubSent === KEY) { mark(); return; }
  if (window.__hubPasted === KEY) return;
  var ed = document.querySelector('rich-textarea .ql-editor, #prompt-textarea, div[contenteditable="true"][role="textbox"], div[contenteditable="true"], textarea');
  if (!ed || !ed.getClientRects().length) return;
  window.__hubPasted = KEY;
  function dlButtons(){
    return Array.prototype.filter.call(document.querySelectorAll('button, a[download]'), function(b){
      return /download|tải.*xuống|tải về/i.test((b.getAttribute('aria-label') || '') + ' ' + (b.getAttribute('title') || '') + ' ' + (b.getAttribute('mattooltip') || ''));
    });
  }
  var before = DL ? dlButtons() : [];
  function waitDownload(n){
    var btn = dlButtons().filter(function(b){ return before.indexOf(b) < 0; })[0];
    if (btn) { btn.click(); return; }
    if (n < 120) setTimeout(function(){ waitDownload(n + 1); }, 3000);
  }
  function sent(){ window.__hubSent = KEY; mark(); if (DL) waitDownload(0); }
  ed.focus();
  var ok = false;
  try { ok = document.execCommand('insertText', false, TEXT); } catch (e) {}
  if (!ok || !String(ed.value || ed.innerText || '').trim()) {
    if ('value' in ed) {
      Object.getOwnPropertyDescriptor(Object.getPrototypeOf(ed), 'value').set.call(ed, TEXT);
    } else {
      ed.innerText = TEXT;
    }
    ed.dispatchEvent(new Event('input', { bubbles: true }));
  }
  var tries = 0;
  (function send(){
    var btn = Array.prototype.find.call(document.querySelectorAll('button'), function(b){
      var l = (b.getAttribute('aria-label') || '') + ' ' + (b.getAttribute('data-testid') || '');
      return /send|gửi/i.test(l) && !b.disabled && b.getAttribute('aria-disabled') !== 'true';
    });
    if (btn) { btn.click(); sent(); return; }
    if (++tries < 10) { setTimeout(send, 500); return; }
    ed.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', code: 'Enter', keyCode: 13, which: 13, bubbles: true }));
    sent();
  })();
})();"#;

fn auto_send_script(key: &str, text: &str, auto_download: bool) -> String {
    let enc = |s: &str| serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into());
    AUTO_SEND_JS
        // Thay TEXT sau cùng: nội dung người dùng có thể chứa chữ giống placeholder
        .replacen("__KEY__", &enc(key), 1)
        .replacen("__DL__", if auto_download { "true" } else { "false" }, 1)
        .replacen("__TEXT__", &enc(text), 1)
}

#[cfg(test)]
mod tests {
    #[test]
    fn auto_send_script_escapes_text() {
        let js = super::auto_send_script("t1", "Dòng \"1\"\n__KEY__ __DL__ </script>", true);
        assert!(js.contains(r#"var KEY = "t1", TEXT = "Dòng \"1\"\n__KEY__ __DL__ </script>", DL = true;"#));
        assert!(!js.contains("__TEXT__"));
    }
}

/// Tự dán lời nhắc của bước vào ngăn web và bấm Gửi. Thử mỗi 3 giây trong 10 phút
/// (chờ trang tải xong hoặc người dùng đăng nhập lần đầu); script tự bỏ qua nếu đã dán rồi.
/// Khi URL có dấu `#hub-sent-<key>` (đã gửi) thì gọi `on_sent` một lần rồi dừng.
pub fn auto_send_prompt<F>(
    app: &AppHandle,
    account_id: &str,
    key: &str,
    text: &str,
    auto_download: bool,
    on_sent: F,
) where
    F: FnOnce(&AppHandle) + Send + 'static,
{
    let label = window_label_for_account(account_id);
    let js = auto_send_script(key, text, auto_download);
    let marker = format!("hub-sent-{key}");
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        for _ in 0..200 {
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            let Some(win) = app.get_webview_window(&label) else {
                return;
            };
            if win.url().map(|u| u.as_str().contains(&marker)).unwrap_or(false) {
                on_sent(&app);
                return;
            }
            let _ = win.eval(js.as_str());
        }
    });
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
