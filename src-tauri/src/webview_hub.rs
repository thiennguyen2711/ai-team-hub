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
  var KEY = __KEY__, TEXT = __TEXT__, DL = __DL__, FILES = __FILES__;
  function mark(){
    if (location.hash !== '#hub-sent-' + KEY)
      history.replaceState(history.state, '', location.pathname + location.search + '#hub-sent-' + KEY);
  }
  if (window.__hubSent === KEY) { mark(); return; }
  if (window.__hubPasted === KEY) return;
  var ed = document.querySelector('rich-textarea .ql-editor, #prompt-textarea, div[contenteditable="true"][role="textbox"], div[contenteditable="true"], textarea');
  if (!ed || !ed.getClientRects().length) return;
  // Có file đính kèm: chờ trang tải hẳn và ô chat hiện đủ 8 giây (trang vừa mở thì ô chọn file chưa nhận file)
  if (FILES.length) {
    if (document.readyState !== 'complete') return;
    if (!window.__hubSeenAt) window.__hubSeenAt = Date.now();
    if (Date.now() - window.__hubSeenAt < 8000) return;
  }
  window.__hubPasted = KEY;
  function dlButtons(){
    return Array.prototype.filter.call(document.querySelectorAll('button, a[download]'), function(b){
      return /download|tải.*xuống|tải về/i.test((b.getAttribute('aria-label') || '') + ' ' + (b.getAttribute('title') || '') + ' ' + (b.getAttribute('mattooltip') || ''));
    });
  }
  function genImages(){
    return Array.prototype.filter.call(document.querySelectorAll('generated-image img, single-image img, img.image'), function(i){
      return i.complete && i.naturalWidth >= 256;
    });
  }
  var before = DL ? dlButtons() : [];
  var beforeImgs = DL ? genImages().map(function(i){ return i.src; }) : [];
  // Ảnh mới vẽ đã có đủ độ phân giải trên trang: vẽ ra canvas rồi tự lưu file, không phụ thuộc nút "Tải xuống".
  function saveImage(img){
    try {
      var c = document.createElement('canvas');
      c.width = img.naturalWidth; c.height = img.naturalHeight;
      c.getContext('2d').drawImage(img, 0, 0);
      c.toBlob(function(b){
        if (!b) return clickButton();
        var a = document.createElement('a');
        a.href = URL.createObjectURL(b);
        a.download = 'Gemini_Generated_Image_' + String(KEY).replace(/[^\w-]/g, '') + '.png';
        document.body.appendChild(a); a.click();
      }, 'image/png');
    } catch (e) { clickButton(); }
  }
  function clickButton(){
    var btn = dlButtons().filter(function(b){ return before.indexOf(b) < 0; })[0];
    if (btn) btn.click();
    return !!btn;
  }
  function waitDownload(n){
    var img = genImages().filter(function(i){ return beforeImgs.indexOf(i.src) < 0; }).pop(); // ảnh mới nhất ở cuối
    // Chờ ảnh nét hẳn (>=1000px); quá 1 phút thì lấy ảnh đang có
    if (img && (img.naturalWidth >= 1000 || n >= 20)) { setTimeout(function(){ saveImage(img); }, 3000); return; }
    if (!img && n >= 20 && clickButton()) return;
    if (n < 120) setTimeout(function(){ waitDownload(n + 1); }, 3000);
  }
  function sent(){ window.__hubSent = KEY; mark(); if (DL) waitDownload(0); }
  // Đính kèm file (ảnh) vào khung chat: ưu tiên ô chọn file của trang, không có thì giả lập dán
  function attach(){
    if (!FILES.length) return false;
    var dt = new DataTransfer();
    FILES.forEach(function(f){
      var bin = atob(f.d), u = new Uint8Array(bin.length);
      for (var i = 0; i < bin.length; i++) u[i] = bin.charCodeAt(i);
      dt.items.add(new File([u], f.n, { type: f.t }));
    });
    var inp = Array.prototype.filter.call(document.querySelectorAll('input[type=file]'), function(x){
      var a = x.getAttribute('accept') || '';
      return !a || /image|\*/.test(a);
    })[0];
    if (inp) {
      inp.files = dt.files;
      inp.dispatchEvent(new Event('input', { bubbles: true }));
      inp.dispatchEvent(new Event('change', { bubbles: true }));
    } else {
      ed.dispatchEvent(new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true }));
    }
    return true;
  }
  var attached = attach();
  setTimeout(function(){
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
    var tries = 0, maxTries = attached ? 60 : 10;
    (function send(){
      var btn = Array.prototype.find.call(document.querySelectorAll('button'), function(b){
        var l = (b.getAttribute('aria-label') || '') + ' ' + (b.getAttribute('data-testid') || '');
        return /send|gửi/i.test(l) && !b.disabled && b.getAttribute('aria-disabled') !== 'true';
      });
      if (btn) { btn.click(); sent(); return; }
      if (++tries < maxTries) { setTimeout(send, 500); return; }
      ed.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', code: 'Enter', keyCode: 13, which: 13, bubbles: true }));
      sent();
    })();
  }, attached ? 6000 : 0);
})();"#;

/// Đọc câu trả lời của trợ lý nằm sau đoạn cuối lời nhắc đã gửi. Chữ đứng yên 30 giây mới xếp loại:
/// có ===HET=== là OK, có mã lỗi là ERR. Ghi kết quả vào `#hub-sent-<KEY>-reply-<OK|ERR>-<chữ>` để app đọc.
const READ_REPLY_JS: &str = r#"(function(){
  var KEY = __KEY__, TAIL = __TAIL__, M = '#hub-sent-' + KEY + '-reply-';
  if (location.hash.indexOf(M) === 0) return;
  // Chỉ so chữ cái và số: trang hiển thị có thể khác lời nhắc ở khoảng trắng, dấu câu
  function norm(s){ var o = '', m = []; for (var i = 0; i < s.length; i++) { if (/[\p{L}\p{N}]/u.test(s[i])) { o += s[i].toLowerCase(); m.push(i); } } return [o, m]; }
  var anchor = norm(TAIL)[0].slice(-80), body = document.body.innerText, nb = norm(body), k = nb[0].lastIndexOf(anchor);
  if (!anchor || k < 0) return;
  var reply = body.slice(nb[1][k + anchor.length - 1] + 1).replace(/^[\s.,:;!?)\]"'”»]+/, '').trim(); // bỏ dấu câu cuối lời nhắc
  if (reply !== window.__hubReply) { window.__hubReply = reply; window.__hubReplyAt = Date.now(); return; }
  if (Date.now() - window.__hubReplyAt < 30000) return;
  var code = /===\s*HET\s*===/.test(reply) ? 'OK' : /CHROME CHUA KET NOI|THIEU ANH|CHUA DANG|KHONG DAT/.test(reply) ? 'ERR' : '';
  if (code) history.replaceState(history.state, '', location.pathname + location.search + M + code + '-' + encodeURIComponent(reply.slice(0, 8000)));
})();"#;

fn reply_script(key: &str, prompt: &str) -> String {
    let enc = |s: &str| serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into());
    let tail: String = prompt.chars().rev().take(400).collect::<Vec<_>>().into_iter().rev().collect();
    READ_REPLY_JS.replacen("__KEY__", &enc(key), 1).replacen("__TAIL__", &enc(&tail), 1)
}

/// `#hub-sent-<key>-reply-OK-<chữ>` -> Ok(chữ), `...-ERR-<chữ>` -> Err(chữ); chưa có thì None.
fn parse_reply(fragment: &str, key: &str) -> Option<Result<String, String>> {
    let rest = fragment.strip_prefix(&format!("hub-sent-{key}-reply-"))?;
    let (code, enc) = rest.split_once('-')?;
    let text = url::form_urlencoded::parse(format!("t={enc}").as_bytes()).next()?.1.into_owned();
    Some(if code == "OK" { Ok(text) } else { Err(text) })
}

/// Sau khi gửi lời nhắc: chờ trợ lý trả lời xong (tối đa 30 phút) rồi gọi `on_reply` một lần.
pub fn watch_reply<F>(app: &AppHandle, account_id: &str, key: &str, prompt: &str, on_reply: F)
where
    F: FnOnce(&AppHandle, Result<String, String>) + Send + 'static,
{
    let label = window_label_for_account(account_id);
    let js = reply_script(key, prompt);
    let key = key.to_string();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        for _ in 0..360 {
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            let Some(win) = app.get_webview_window(&label) else {
                break;
            };
            let frag = win.url().ok().and_then(|u| u.fragment().map(str::to_string)).unwrap_or_default();
            if let Some(res) = parse_reply(&frag, &key) {
                on_reply(&app, res);
                return;
            }
            let _ = win.eval(js.as_str());
        }
        on_reply(
            &app,
            Err("Không đọc được câu trả lời trong 30 phút (ngăn web bị đóng hoặc chưa trả lời xong). Mở ngăn web xem tay.".into()),
        );
    });
}

/// File gửi kèm vào khung chat của ngăn web.
pub struct WebAttachment {
    pub name: String,
    pub mime: &'static str,
    pub bytes: Vec<u8>,
}

/// Lấy file cần đính kèm từ các dòng `DINH-KEM: duong/dan.jpg` trong kết quả bước trước.
/// Chỉ nhận file ảnh nằm trong thư mục dự án, tối đa 15 MB mỗi file.
pub fn collect_attachments(workspace_dir: &std::path::Path, upstream_text: &str) -> Vec<WebAttachment> {
    let mut out: Vec<WebAttachment> = Vec::new();
    const TAG: &str = "DINH-KEM:";
    for line in upstream_text.lines() {
        let Some(i) = line.find(TAG) else {
            continue;
        };
        for raw in line[i + TAG.len()..].split(',') {
            // Đường dẫn không có khoảng trắng; phần sau khoảng trắng đầu tiên là chữ khác (vd " | [Bước sau]")
            let raw = raw.trim().split_whitespace().next().unwrap_or("");
            let rel = raw.trim_matches(|c| c == '`' || c == '"' || c == '\'' || c == '*');
            let mime = match rel.rsplit('.').next().map(|e| e.to_lowercase()).as_deref() {
                Some("jpg") | Some("jpeg") => "image/jpeg",
                Some("png") => "image/png",
                Some("webp") => "image/webp",
                Some("gif") => "image/gif",
                _ => continue,
            };
            let Ok(abs) = crate::sandbox::resolve_jailed_path(workspace_dir, rel) else {
                continue;
            };
            // Chỉ gửi file mới làm trong 12 giờ qua: tránh đăng nhầm ảnh cũ khi bước trước không tạo được ảnh mới
            let fresh = std::fs::metadata(&abs)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age.as_secs() < 12 * 3600);
            if !fresh {
                continue;
            }
            let Ok(bytes) = std::fs::read(&abs) else {
                continue;
            };
            let name = abs.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if bytes.is_empty() || bytes.len() > 15 * 1024 * 1024 || out.iter().any(|a| a.name == name) {
                continue;
            }
            out.push(WebAttachment { name, mime, bytes });
        }
    }
    out
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        s.push(T[(n >> 18 & 63) as usize] as char);
        s.push(T[(n >> 12 & 63) as usize] as char);
        s.push(if c.len() > 1 { T[(n >> 6 & 63) as usize] as char } else { '=' });
        s.push(if c.len() > 2 { T[(n & 63) as usize] as char } else { '=' });
    }
    s
}

fn auto_send_script(key: &str, text: &str, auto_download: bool, files: &[WebAttachment]) -> String {
    let enc = |s: &str| serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into());
    let files_json = serde_json::Value::Array(
        files
            .iter()
            .map(|f| serde_json::json!({ "n": f.name, "t": f.mime, "d": base64(&f.bytes) }))
            .collect(),
    )
    .to_string();
    AUTO_SEND_JS
        // Thay TEXT sau cùng: nội dung người dùng có thể chứa chữ giống placeholder
        .replacen("__KEY__", &enc(key), 1)
        .replacen("__DL__", if auto_download { "true" } else { "false" }, 1)
        .replacen("__FILES__", &files_json, 1)
        .replacen("__TEXT__", &enc(text), 1)
}

#[cfg(test)]
mod tests {
    #[test]
    fn auto_send_script_escapes_text() {
        let files = [super::WebAttachment { name: "a.png".into(), mime: "image/png", bytes: b"Ma".to_vec() }];
        let js = super::auto_send_script("t1", "Dòng \"1\"\n__KEY__ __FILES__ </script>", true, &files);
        assert!(js.contains(r#"var KEY = "t1", TEXT = "Dòng \"1\"\n__KEY__ __FILES__ </script>", DL = true, FILES = [{"#));
        assert!(js.contains(r#""d":"TWE=""#) && js.contains(r#""n":"a.png""#));
        assert!(!js.contains("__TEXT__"));
    }

    #[test]
    fn parse_reply_reads_code_and_text() {
        let k = "task-1";
        assert_eq!(super::parse_reply("hub-sent-task-1", k), None);
        assert_eq!(super::parse_reply("hub-sent-task-1-reply-OK-DA%20DANG%0A%3D%3D%3DHET%3D%3D%3D%20%2B%26", k), Some(Ok("DA DANG\n===HET=== +&".into())));
        assert_eq!(super::parse_reply("hub-sent-task-1-reply-ERR-CHROME%20CHUA%20KET%20NOI", k), Some(Err("CHROME CHUA KET NOI".into())));
        assert_eq!(super::parse_reply("hub-sent-task-2-reply-OK-x", k), None);
        assert!(super::reply_script(k, "Lời \"nhắc\"").contains(r#"KEY = "task-1", TAIL = "Lời \"nhắc\"""#));
    }

    #[test]
    fn base64_matches_rfc4648() {
        assert_eq!(super::base64(b""), "");
        assert_eq!(super::base64(b"M"), "TQ==");
        assert_eq!(super::base64(b"Ma"), "TWE=");
        assert_eq!(super::base64(b"Man"), "TWFu");
        assert_eq!(super::base64(&[255, 254, 253, 0]), "//79AA==");
    }

    #[test]
    fn collect_attachments_reads_only_marked_images_inside_workspace() {
        let ws = std::env::temp_dir().join(format!("hub_att_{}", std::process::id()));
        std::fs::create_dir_all(ws.join("gui-muse")).unwrap();
        std::fs::write(ws.join("gui-muse/x.jpg"), b"jpg").unwrap();
        std::fs::write(ws.join("note.txt"), b"txt").unwrap();
        let text = "Báo cáo\nmedia/khong-dinh-kem.png\n- **DINH-KEM:** `gui-muse/x.jpg`, note.txt, ../ngoai.png\n[Bước 3] xong DINH-KEM: gui-muse/x.jpg | [Bước 4] ...";
        let got = super::collect_attachments(&ws, text);
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].name.as_str(), got[0].mime, got[0].bytes.as_slice()), ("x.jpg", "image/jpeg", &b"jpg"[..]));
        let _ = std::fs::remove_dir_all(&ws);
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
    files: Vec<WebAttachment>,
    on_sent: F,
) where
    F: FnOnce(&AppHandle) + Send + 'static,
{
    let label = window_label_for_account(account_id);
    let js = auto_send_script(key, text, auto_download, &files);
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
