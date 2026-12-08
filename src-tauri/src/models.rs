use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlatformKind {
    Antigravity,
    Claude,
    Gemini,
    ChatGpt,
    DeepSeek,
    Muse,
    Suno,
}

impl PlatformKind {
    pub fn display_name(&self) -> &'static str {
        match self {
            PlatformKind::Antigravity => "Antigravity",
            PlatformKind::Claude => "Claude",
            PlatformKind::Gemini => "Gemini",
            PlatformKind::ChatGpt => "ChatGPT",
            PlatformKind::DeepSeek => "DeepSeek",
            PlatformKind::Muse => "Muse",
            PlatformKind::Suno => "Suno",
        }
    }

    pub fn default_url(&self) -> &'static str {
        match self {
            PlatformKind::Antigravity => "https://antigravity.google",
            PlatformKind::Claude => "https://claude.ai/new",
            PlatformKind::Gemini => "https://gemini.google.com/app",
            PlatformKind::ChatGpt => "https://chatgpt.com",
            PlatformKind::DeepSeek => "https://chat.deepseek.com",
            PlatformKind::Muse => "https://www.muse.ai",
            PlatformKind::Suno => "https://suno.com/create",
        }
    }

    pub fn default_cli(&self) -> &'static str {
        match self {
            PlatformKind::Antigravity => "agy",
            PlatformKind::Claude => "claude",
            PlatformKind::Gemini => "gemini",
            PlatformKind::ChatGpt => "codex",
            PlatformKind::DeepSeek => "",
            PlatformKind::Muse => "",
            PlatformKind::Suno => "",
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            PlatformKind::Antigravity => "antigravity",
            PlatformKind::Claude => "claude",
            PlatformKind::Gemini => "gemini",
            PlatformKind::ChatGpt => "chatgpt",
            PlatformKind::DeepSeek => "deepseek",
            PlatformKind::Muse => "muse",
            PlatformKind::Suno => "suno",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_lowercase().as_str() {
            "antigravity" | "agy" => PlatformKind::Antigravity,
            "claude" => PlatformKind::Claude,
            "gemini" => PlatformKind::Gemini,
            "chatgpt" | "codex" | "openai" => PlatformKind::ChatGpt,
            "deepseek" => PlatformKind::DeepSeek,
            "muse" => PlatformKind::Muse,
            "suno" => PlatformKind::Suno,
            _ => PlatformKind::Gemini,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionMode {
    Cli,
    WebIsolated,
}

impl ConnectionMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            ConnectionMode::Cli => "cli",
            ConnectionMode::WebIsolated => "web_isolated",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "cli" => ConnectionMode::Cli,
            _ => ConnectionMode::WebIsolated,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountProfile {
    pub id: String,
    pub label: String,
    pub account_hint: String,
    pub platform: PlatformKind,
    pub mode: ConnectionMode,
    pub cli_command: String,
    pub web_url: String,
    pub profile_dir: String,
    pub priority: i32,
    pub enabled: bool,
    pub cooldown_until: Option<i64>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewAccountInput {
    pub label: String,
    pub account_hint: String,
    pub platform: PlatformKind,
    pub mode: ConnectionMode,
    pub cli_command: Option<String>,
    pub web_url: Option<String>,
    pub priority: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepTemplate {
    pub step_key: String,
    pub title: String,
    pub role_name: String,
    pub preferred_platforms: Vec<PlatformKind>,
    pub depends_on: Vec<String>,
    pub prompt_template: String,
    pub target_file: Option<String>,
    pub expects_download: bool,
    /// Tài khoản được ưu tiên cho bước này; trống thì theo thứ tự ưu tiên chung
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main_account_id: Option<String>,
    /// Cho AI tự chạy lệnh trong thư mục dự án (dựng video...), chờ tối đa 30 phút
    #[serde(default)]
    pub allow_commands: bool,
    /// Bước tải file: gom mọi file tải về tới khi người dùng bấm Hoàn tất
    #[serde(default)]
    pub collect_downloads: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowPreset {
    pub id: String,
    pub name: String,
    pub description: String,
    pub steps: Vec<StepTemplate>,
}

impl WorkflowPreset {
    /// Chặn quy trình làm bộ lập lịch DAG treo: trùng mã bước, phụ thuộc thiếu hoặc vòng tròn.
    pub fn validate(&self) -> Result<(), String> {
        let keys: HashSet<&str> = self.steps.iter().map(|s| s.step_key.as_str()).collect();
        if self.steps.is_empty() || keys.len() != self.steps.len() {
            return Err("Quy trình trống hoặc có mã bước bị trùng".into());
        }
        if self
            .steps
            .iter()
            .any(|s| s.depends_on.iter().any(|d| !keys.contains(d.as_str())))
        {
            return Err("Quy trình phụ thuộc vào bước không tồn tại".into());
        }
        let mut resolved: HashSet<&str> = HashSet::new();
        while resolved.len() < self.steps.len() {
            let before = resolved.len();
            for s in &self.steps {
                if s.depends_on.iter().all(|d| resolved.contains(d.as_str())) {
                    resolved.insert(s.step_key.as_str());
                }
            }
            if resolved.len() == before {
                return Err("Quy trình có các bước phụ thuộc vòng tròn".into());
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Pending,
    Running,
    WaitingWeb,
    Done,
    Failed,
}

impl TaskStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            TaskStatus::Pending => "pending",
            TaskStatus::Running => "running",
            TaskStatus::WaitingWeb => "waiting_web",
            TaskStatus::Done => "done",
            TaskStatus::Failed => "failed",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "running" => TaskStatus::Running,
            "waiting_web" => TaskStatus::WaitingWeb,
            "done" => TaskStatus::Done,
            "failed" => TaskStatus::Failed,
            _ => TaskStatus::Pending,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)] // AI thường không trả đủ trường (nhất là `artifacts`)
pub struct HandoffPacket {
    pub summary: String,
    pub title_suggestion: String,
    pub style_tags: String,
    pub main_content: String,
    pub artifacts: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskNode {
    pub id: String,
    pub run_id: String,
    pub step_key: String,
    pub title: String,
    pub role_name: String,
    pub preferred_platforms: Vec<PlatformKind>,
    pub depends_on: Vec<String>,
    pub target_file: Option<String>,
    pub expects_download: bool,
    #[serde(default)]
    pub allow_commands: bool,
    #[serde(default)]
    pub collect_downloads: bool,
    pub status: TaskStatus,
    pub assigned_account_id: Option<String>,
    pub assigned_account_label: Option<String>,
    pub assigned_mode: Option<ConnectionMode>,
    pub prompt_payload: String,
    pub handoff: Option<HandoffPacket>,
    pub output_files: Vec<String>,
    pub error_note: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowRun {
    pub id: String,
    pub goal: String,
    pub workspace_dir: String,
    pub preset_name: String,
    pub dry_run: bool,
    pub status: String,
    pub created_at: String,
    pub tasks: Vec<TaskNode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FailoverEvent {
    pub id: String,
    pub run_id: String,
    pub task_title: String,
    pub from_account: String,
    pub to_account: String,
    pub reason: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResourceSnapshot {
    pub app_ram_mb: f64,
    pub active_cli_workers: usize,
    pub awake_webviews: usize,
    pub awake_webview_labels: Vec<String>,
    pub total_failovers: usize,
    pub max_parallel_workers: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CliDetectionStatus {
    pub platform: PlatformKind,
    pub command: String,
    pub installed: bool,
    pub resolved_path: Option<String>,
}

/// Lịch chạy tự động. Thời điểm là giây epoch; `every_seconds = 0` là chạy 1 lần.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Schedule {
    #[serde(default)]
    pub id: String,
    pub goal: String,
    pub workspace_dir: String,
    pub preset_id: String,
    pub dry_run: bool,
    pub next_run_at: i64,
    pub every_seconds: i64,
    pub runs_left: i64,
    #[serde(default)]
    pub last_note: Option<String>,
}

impl Schedule {
    pub fn validate(&self, now: i64) -> Result<(), String> {
        if self.goal.trim().is_empty() || self.workspace_dir.trim().is_empty() {
            return Err("Cần có đề bài và thư mục dự án.".into());
        }
        if !(1..=1000).contains(&self.runs_left) {
            return Err("Số lần chạy phải từ 1 đến 1000.".into());
        }
        if self.runs_left > 1 && self.every_seconds < 3600 {
            return Err("Chu kỳ lặp tối thiểu là 1 giờ.".into());
        }
        if self.next_run_at < now - 60 {
            return Err("Giờ chạy đã qua, hãy chọn lại.".into());
        }
        Ok(())
    }

    /// Tính 1 lượt vừa chạy. Các lượt lỡ khi app đóng bị bỏ qua, không chạy dồn.
    pub fn advance(&mut self, now: i64) {
        self.runs_left -= 1;
        if self.runs_left > 0 {
            let every = self.every_seconds.max(1);
            self.next_run_at += ((now - self.next_run_at) / every + 1) * every;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedule_validates_and_skips_missed_slots() {
        let mut s = Schedule {
            id: String::new(),
            goal: "g".into(),
            workspace_dir: "C:\\temp".into(),
            preset_id: "p".into(),
            dry_run: true,
            next_run_at: 10_000,
            every_seconds: 3600,
            runs_left: 3,
            last_note: None,
        };
        assert!(s.validate(10_000).is_ok());
        assert!(s.validate(20_000).is_err());

        // Mở app trễ 2,5 giờ: chạy 1 lần rồi nhảy tới mốc tương lai gần nhất
        s.advance(19_000);
        assert_eq!((s.runs_left, s.next_run_at), (2, 20_800));

        s.every_seconds = 60;
        assert!(s.validate(20_000).is_err());
    }

    fn preset(steps: &[(&str, &[&str])]) -> WorkflowPreset {
        WorkflowPreset {
            id: "t".into(),
            name: "t".into(),
            description: String::new(),
            steps: steps
                .iter()
                .map(|(key, deps)| StepTemplate {
                    step_key: key.to_string(),
                    title: key.to_string(),
                    role_name: "t".into(),
                    preferred_platforms: vec![PlatformKind::Claude],
                    depends_on: deps.iter().map(|d| d.to_string()).collect(),
                    prompt_template: String::new(),
                    target_file: None,
                    expects_download: false,
                    main_account_id: None,
                    allow_commands: false,
                    collect_downloads: false,
                })
                .collect(),
        }
    }

    #[test]
    fn validates_dag_shape() {
        assert!(preset(&[("a", &[]), ("b", &["a"])]).validate().is_ok());
        assert!(preset(&[("a", &["b"]), ("b", &["a"])]).validate().is_err());
        assert!(preset(&[("a", &[]), ("a", &[])]).validate().is_err());
        assert!(preset(&[("a", &["x"])]).validate().is_err());
        assert!(preset(&[]).validate().is_err());
    }

    #[test]
    fn default_presets_are_valid() {
        for p in crate::db::default_presets() {
            assert!(p.validate().is_ok(), "{}", p.id);
        }
    }

    #[test]
    fn handoff_accepts_missing_fields() {
        let pkt: HandoffPacket =
            serde_json::from_str(r#"{"summary":"s","main_content":"c"}"#).unwrap();
        assert_eq!(pkt.main_content, "c");
        assert!(pkt.artifacts.is_empty());
    }
}
