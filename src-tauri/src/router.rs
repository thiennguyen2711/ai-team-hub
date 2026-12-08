use crate::models::{AccountProfile, PlatformKind};
use std::collections::HashSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailoverDecision {
    pub should_failover: bool,
    pub cooldown_secs: i64,
    pub human_reason: String,
}

/// Chọn danh sách tài khoản ứng viên theo đúng thứ tự ưu tiên Platform -> Priority,
/// tự động bỏ qua các tài khoản đang tắt, đang trong thời gian chờ hồi lượt (cooldown),
/// hoặc đã thử thất bại trong cùng bước công việc.
pub fn select_candidate_accounts(
    preferred_platforms: &[PlatformKind],
    all_accounts: &[AccountProfile],
    now_epoch: i64,
    tried_ids: &HashSet<String>,
    expects_download: bool,
) -> Vec<AccountProfile> {
    let mut ordered = Vec::new();
    let mut seen_ids = HashSet::new();

    for platform in preferred_platforms {
        let mut matching: Vec<&AccountProfile> = all_accounts
            .iter()
            .filter(|acc| {
                acc.enabled
                    && acc.platform == *platform
                    // Muse (Meta AI) chỉ trả chữ: quy trình cũ còn ghi nó ở bước tải file thì bỏ qua
                    && !(expects_download && acc.platform == PlatformKind::Muse)
                    && !tried_ids.contains(&acc.id)
                    && acc.cooldown_until.map_or(true, |until| until <= now_epoch)
            })
            .collect();
        matching.sort_by_key(|a| a.priority);

        for acc in matching {
            if seen_ids.insert(acc.id.clone()) {
                ordered.push(acc.clone());
            }
        }
    }

    // Nếu không phải bước tạo nhạc đặc thù (Suno), cho phép lấy thêm các tài khoản văn bản/code khác làm phao cứu sinh cuối
    if !expects_download {
        let mut rescue: Vec<&AccountProfile> = all_accounts
            .iter()
            .filter(|acc| {
                acc.enabled
                    && acc.platform != PlatformKind::Suno
                    && !tried_ids.contains(&acc.id)
                    && !seen_ids.contains(&acc.id)
                    && acc.cooldown_until.map_or(true, |until| until <= now_epoch)
            })
            .collect();
        rescue.sort_by_key(|a| a.priority);
        for acc in rescue {
            if seen_ids.insert(acc.id.clone()) {
                ordered.push(acc.clone());
            }
        }
    }

    ordered
}

/// Phân tích thông báo lỗi từ CLI / tiến trình để quyết định tự động chuyển tài khoản và đặt thời gian nghỉ (cooldown).
pub fn classify_error_for_failover(raw_err: &str) -> FailoverDecision {
    let lower = raw_err.to_lowercase();

    // Lỗi do nội dung quá dài không phải lỗi của tài khoản
    if lower.contains("context length")
        || lower.contains("context window")
        || lower.contains("maximum context")
        || lower.contains("prompt is too long")
    {
        return FailoverDecision {
            should_failover: true,
            cooldown_secs: 0,
            human_reason: "Nội dung quá dài so với giới hạn của model (không khóa tài khoản)".into(),
        };
    }

    if lower.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == "429")
        || lower.contains("rate limit")
        || lower.contains("rate_limit")
        || lower.contains("quota")
        || lower.contains("usage limit")
        || lower.contains("5-hour")
        || lower.contains("limit reached")
        || lower.contains("too many requests")
    {
        return FailoverDecision {
            should_failover: true,
            cooldown_secs: 1800, // Tạm nghỉ 30 phút chờ hồi lượt
            human_reason: "Chạm giới hạn lượt dùng (Quota / 5-hour limit)".into(),
        };
    }

    if lower.contains("not found")
        || lower.contains("not recognized")
        || lower.contains("os error 2")
        || lower.contains("cannot find the file")
        || lower.contains("chưa cài")
    {
        return FailoverDecision {
            should_failover: true,
            cooldown_secs: 300,
            human_reason: "Máy chưa cài CLI này — tự chuyển sang tài khoản/ngăn Web dự phòng".into(),
        };
    }

    if lower.contains("timeout")
        || lower.contains("timed out")
        || lower.contains("overloaded")
        || lower.contains("503")
        || lower.contains("connection")
    {
        return FailoverDecision {
            should_failover: true,
            cooldown_secs: 120,
            human_reason: "Máy chủ quá tải hoặc mất kết nối tạm thời".into(),
        };
    }

    FailoverDecision {
        should_failover: true,
        cooldown_secs: 60,
        human_reason: format!(
            "Tiến trình báo lỗi ({}) — chuyển sang tài khoản dự phòng",
            raw_err.chars().take(80).collect::<String>()
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::ConnectionMode;

    fn mock_acc(
        id: &str,
        platform: PlatformKind,
        priority: i32,
        cooldown_until: Option<i64>,
    ) -> AccountProfile {
        AccountProfile {
            id: id.into(),
            label: id.into(),
            account_hint: "test".into(),
            platform,
            mode: ConnectionMode::Cli,
            cli_command: platform.default_cli().into(),
            web_url: platform.default_url().into(),
            profile_dir: "C:\\temp".into(),
            priority,
            enabled: true,
            cooldown_until,
            last_error: None,
        }
    }

    #[test]
    fn prioritizes_same_platform_by_priority_then_falls_back_to_next_platform() {
        let now = 1_700_000_000;
        let accounts = vec![
            mock_acc("claude_2", PlatformKind::Claude, 2, None),
            mock_acc("claude_1_cooldown", PlatformKind::Claude, 1, Some(now + 600)),
            mock_acc("gemini_1", PlatformKind::Gemini, 1, None),
            mock_acc("suno_1", PlatformKind::Suno, 1, None),
        ];

        let candidates = select_candidate_accounts(
            &[PlatformKind::Claude, PlatformKind::Gemini],
            &accounts,
            now,
            &HashSet::new(),
            false,
        );

        assert_eq!(candidates.len(), 2);
        assert_eq!(candidates[0].id, "claude_2");
        assert_eq!(candidates[1].id, "gemini_1");
    }

    #[test]
    fn long_prompt_does_not_cool_down_account() {
        let d = classify_error_for_failover("maximum context length exceeded");
        assert_eq!(d.cooldown_secs, 0);
        let d = classify_error_for_failover("processed 14290 tokens then crashed");
        assert_ne!(d.cooldown_secs, 1800);
    }

    #[test]
    fn classifies_quota_and_missing_cli_accurately() {
        let d1 = classify_error_for_failover("Error 429: Claude Pro 5-hour usage limit reached");
        assert!(d1.should_failover);
        assert_eq!(d1.cooldown_secs, 1800);

        let d2 = classify_error_for_failover("program not found: os error 2");
        assert!(d2.should_failover);
        assert_eq!(d2.cooldown_secs, 300);
    }
}
