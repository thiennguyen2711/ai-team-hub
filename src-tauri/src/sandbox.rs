use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};
use tokio::sync::Mutex as AsyncMutex;

/// Kiểm tra và khóa chặt đường dẫn file chỉ được phép nằm bên trong thư mục dự án đã cấp phép.
pub fn resolve_jailed_path(workspace_dir: &Path, relative_path: &str) -> Result<PathBuf, String> {
    let trimmed = relative_path.trim().trim_start_matches(['/', '\\']);
    if trimmed.is_empty() {
        return Err("Đường dẫn file trống".into());
    }

    let rel = Path::new(trimmed);
    for comp in rel.components() {
        match comp {
            Component::Normal(_) | Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!(
                    "Từ chối truy cập: Đường dẫn `{relative_path}` cố vượt ra ngoài thư mục dự án!"
                ));
            }
        }
    }

    std::fs::create_dir_all(workspace_dir).map_err(|e| e.to_string())?;
    let canon_root = workspace_dir
        .canonicalize()
        .map_err(|e| format!("Không thể xác thực thư mục dự án: {e}"))?;

    let target = canon_root.join(rel);
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let canon_parent = parent.canonicalize().map_err(|e| e.to_string())?;
        if !canon_parent.starts_with(&canon_root) {
            return Err("Từ chối truy cập: Thư mục cha nằm ngoài vùng an toàn!".into());
        }
    }

    Ok(target)
}

/// Giữ lại bản cũ trước khi ghi đè file đã có.
pub fn backup_if_exists(target: &Path) -> Result<(), String> {
    if target.is_file() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let mut name = target.as_os_str().to_owned();
        name.push(format!(".bak-{stamp}"));
        std::fs::copy(target, PathBuf::from(name))
            .map_err(|e| format!("Không sao lưu được file cũ: {e}"))?;
    }
    Ok(())
}

/// Quản lý khóa ghi theo từng file (File Lease Lock) để 2 tiến trình AI chạy song song không bao giờ ghi đè làm hỏng file của nhau.
#[derive(Default, Clone)]
pub struct FileLeaseManager {
    locks: Arc<StdMutex<HashMap<PathBuf, Arc<AsyncMutex<()>>>>>,
}

impl FileLeaseManager {
    pub fn new() -> Self {
        Self::default()
    }

    fn get_file_mutex(&self, path: &Path) -> Arc<AsyncMutex<()>> {
        let mut map = self.locks.lock().expect("file lease map poisoned");
        map.entry(path.to_path_buf())
            .or_insert_with(|| Arc::new(AsyncMutex::new(())))
            .clone()
    }

    pub async fn write_guarded(
        &self,
        workspace_dir: &Path,
        relative_path: &str,
        content: &str,
    ) -> Result<PathBuf, String> {
        let target = resolve_jailed_path(workspace_dir, relative_path)?;
        let file_lock = self.get_file_mutex(&target);
        let _guard = file_lock.lock().await;
        backup_if_exists(&target)?;

        tokio::fs::write(&target, content.as_bytes())
            .await
            .map_err(|e| format!("Lỗi ghi file `{relative_path}`: {e}"))?;

        Ok(target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn prevents_path_traversal_outside_workspace() {
        let tmp = std::env::temp_dir().join(format!("hub_jail_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();

        assert!(resolve_jailed_path(&tmp, "../secret.txt").is_err());
        assert!(resolve_jailed_path(&tmp, "..\\Windows\\win.ini").is_err());
        assert!(resolve_jailed_path(&tmp, "C:\\Windows\\system.ini").is_err());
        assert!(resolve_jailed_path(&tmp, "output/ket-qua.md").is_ok());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn keeps_backup_when_overwriting() {
        let tmp = std::env::temp_dir().join(format!("hub_bak_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::write(tmp.join("a.md"), "cu").unwrap();

        FileLeaseManager::new()
            .write_guarded(&tmp, "a.md", "moi")
            .await
            .unwrap();

        let backup = std::fs::read_dir(&tmp)
            .unwrap()
            .filter_map(Result::ok)
            .find(|e| e.file_name().to_string_lossy().starts_with("a.md.bak-"))
            .expect("thieu ban sao luu");
        assert_eq!(std::fs::read_to_string(backup.path()).unwrap(), "cu");

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn serializes_concurrent_writes_to_same_file() {
        let tmp = std::env::temp_dir().join(format!("hub_lock_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let mgr = FileLeaseManager::new();

        let m1 = mgr.clone();
        let t1 = tmp.clone();
        let h1 = tokio::spawn(async move {
            m1.write_guarded(&t1, "chung.md", "Noi dung tu AI 1").await
        });

        let m2 = mgr.clone();
        let t2 = tmp.clone();
        let h2 = tokio::spawn(async move {
            m2.write_guarded(&t2, "chung.md", "Noi dung tu AI 2").await
        });

        assert!(h1.await.unwrap().is_ok());
        assert!(h2.await.unwrap().is_ok());
        let text = std::fs::read_to_string(tmp.join("chung.md")).unwrap();
        assert!(text == "Noi dung tu AI 1" || text == "Noi dung tu AI 2");

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
