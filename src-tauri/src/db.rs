use crate::models::{
    AccountProfile, ConnectionMode, FailoverEvent, HandoffPacket, NewAccountInput, PlatformKind,
    Schedule, StepTemplate, TaskNode, TaskStatus, WorkflowPreset, WorkflowRun,
};
use chrono::{Local, Utc};
use rusqlite::{params, Connection};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use uuid::Uuid;

pub struct HubDb {
    conn: Mutex<Connection>,
    pub base_data_dir: PathBuf,
}

impl HubDb {
    pub fn open(base_data_dir: PathBuf) -> Result<Self, String> {
        std::fs::create_dir_all(&base_data_dir).map_err(|e| e.to_string())?;
        let profiles_root = base_data_dir.join("profiles");
        std::fs::create_dir_all(&profiles_root).map_err(|e| e.to_string())?;

        let db_path = base_data_dir.join("ai_team_hub.sqlite3");
        let conn = Connection::open(&db_path).map_err(|e| e.to_string())?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA foreign_keys = ON;
             CREATE TABLE IF NOT EXISTS accounts (
                 id TEXT PRIMARY KEY,
                 label TEXT NOT NULL,
                 account_hint TEXT NOT NULL,
                 platform TEXT NOT NULL,
                 mode TEXT NOT NULL,
                 cli_command TEXT NOT NULL,
                 web_url TEXT NOT NULL,
                 profile_dir TEXT NOT NULL,
                 priority INTEGER NOT NULL DEFAULT 10,
                 enabled INTEGER NOT NULL DEFAULT 1,
                 cooldown_until INTEGER,
                 last_error TEXT
             );
             CREATE TABLE IF NOT EXISTS presets (
                 id TEXT PRIMARY KEY,
                 name TEXT NOT NULL,
                 description TEXT NOT NULL,
                 steps_json TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS runs (
                 id TEXT PRIMARY KEY,
                 goal TEXT NOT NULL,
                 workspace_dir TEXT NOT NULL,
                 preset_name TEXT NOT NULL,
                 dry_run INTEGER NOT NULL DEFAULT 0,
                 status TEXT NOT NULL,
                 created_at TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS tasks (
                 id TEXT PRIMARY KEY,
                 run_id TEXT NOT NULL,
                 ord INTEGER NOT NULL,
                 step_key TEXT NOT NULL,
                 title TEXT NOT NULL,
                 role_name TEXT NOT NULL,
                 preferred_platforms_json TEXT NOT NULL,
                 depends_on_json TEXT NOT NULL,
                 target_file TEXT,
                 expects_download INTEGER NOT NULL DEFAULT 0,
                 status TEXT NOT NULL,
                 assigned_account_id TEXT,
                 assigned_account_label TEXT,
                 assigned_mode TEXT,
                 prompt_payload TEXT NOT NULL,
                 handoff_json TEXT,
                 output_files_json TEXT NOT NULL,
                 error_note TEXT,
                 updated_at TEXT NOT NULL,
                 allow_commands INTEGER NOT NULL DEFAULT 0,
                 collect_downloads INTEGER NOT NULL DEFAULT 0,
                 FOREIGN KEY(run_id) REFERENCES runs(id) ON DELETE CASCADE
             );
             CREATE TABLE IF NOT EXISTS failover_events (
                 id TEXT PRIMARY KEY,
                 run_id TEXT NOT NULL,
                 task_title TEXT NOT NULL,
                 from_account TEXT NOT NULL,
                 to_account TEXT NOT NULL,
                 reason TEXT NOT NULL,
                 created_at TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS schedules (
                 id TEXT PRIMARY KEY,
                 goal TEXT NOT NULL,
                 workspace_dir TEXT NOT NULL,
                 preset_id TEXT NOT NULL,
                 dry_run INTEGER NOT NULL DEFAULT 0,
                 next_run_at INTEGER NOT NULL,
                 every_seconds INTEGER NOT NULL,
                 runs_left INTEGER NOT NULL,
                 last_note TEXT
             );",
        )
        .map_err(|e| e.to_string())?;
        // Cột thêm sau cho dữ liệu cũ: đã có thì bỏ qua lỗi
        for col in ["allow_commands", "collect_downloads"] {
            let _ = conn.execute(
                &format!("ALTER TABLE tasks ADD COLUMN {col} INTEGER NOT NULL DEFAULT 0"),
                [],
            );
        }

        let db = Self {
            conn: Mutex::new(conn),
            base_data_dir,
        };
        db.seed_defaults_if_empty()?;
        Ok(db)
    }

    fn seed_defaults_if_empty(&self) -> Result<(), String> {
        let count: i64 = {
            let conn = self.conn.lock().map_err(|e| e.to_string())?;
            conn.query_row("SELECT COUNT(*) FROM accounts", [], |r| r.get(0))
                .map_err(|e| e.to_string())?
        };

        if count == 0 {
            let defaults = vec![
                NewAccountInput {
                    label: "Antigravity — Trợ lý Code Chính".into(),
                    account_hint: "Tài khoản Google Antigravity".into(),
                    platform: PlatformKind::Antigravity,
                    mode: ConnectionMode::Cli,
                    cli_command: Some("agy".into()),
                    web_url: None,
                    priority: 1,
                },
                NewAccountInput {
                    label: "Claude Pro — Tài khoản 1 (Chính)".into(),
                    account_hint: "Email cá nhân (Gói Pro)".into(),
                    platform: PlatformKind::Claude,
                    mode: ConnectionMode::Cli,
                    cli_command: Some("claude".into()),
                    web_url: None,
                    priority: 1,
                },
                NewAccountInput {
                    label: "Claude — Tài khoản 2 (Dự phòng Web)".into(),
                    account_hint: "Email dự phòng khi nick 1 chạm giới hạn 5h".into(),
                    platform: PlatformKind::Claude,
                    mode: ConnectionMode::WebIsolated,
                    cli_command: Some("claude".into()),
                    web_url: Some("https://claude.ai/new".into()),
                    priority: 2,
                },
                NewAccountInput {
                    label: "Gemini Pro — Gmail 1".into(),
                    account_hint: "Gmail Pro dung lượng ngữ cảnh lớn".into(),
                    platform: PlatformKind::Gemini,
                    mode: ConnectionMode::Cli,
                    cli_command: Some("gemini".into()),
                    web_url: None,
                    priority: 1,
                },
                NewAccountInput {
                    label: "ChatGPT Pro — Tài khoản Chính".into(),
                    account_hint: "Gói Plus/Pro (Codex CLI / Web)".into(),
                    platform: PlatformKind::ChatGpt,
                    mode: ConnectionMode::Cli,
                    cli_command: Some("codex".into()),
                    web_url: None,
                    priority: 1,
                },
                NewAccountInput {
                    label: "DeepSeek — Ngăn Web Suy Luận".into(),
                    account_hint: "Tài khoản DeepSeek R1/V3 miễn phí".into(),
                    platform: PlatformKind::DeepSeek,
                    mode: ConnectionMode::WebIsolated,
                    cli_command: None,
                    web_url: Some("https://chat.deepseek.com".into()),
                    priority: 1,
                },
                NewAccountInput {
                    label: "Suno Pro — Gmail Âm Nhạc".into(),
                    account_hint: "Ngăn Cookie riêng biệt cho Suno Pro".into(),
                    platform: PlatformKind::Suno,
                    mode: ConnectionMode::WebIsolated,
                    cli_command: None,
                    web_url: Some("https://suno.com/create".into()),
                    priority: 1,
                },
                NewAccountInput {
                    label: "Muse — Phòng Sáng Tạo Media".into(),
                    account_hint: "Ngăn Cookie riêng biệt cho Muse".into(),
                    platform: PlatformKind::Muse,
                    mode: ConnectionMode::WebIsolated,
                    cli_command: None,
                    web_url: Some("https://www.muse.ai".into()),
                    priority: 1,
                },
            ];
            for item in defaults {
                self.add_account(item)?;
            }
        }

        // Chỉ tạo quy trình mẫu lần đầu: người dùng xóa hết thì không tự hiện lại
        let (preset_count, seeded): (i64, i64) = {
            let conn = self.conn.lock().map_err(|e| e.to_string())?;
            let count = conn
                .query_row("SELECT COUNT(*) FROM presets", [], |r| r.get(0))
                .map_err(|e| e.to_string())?;
            let seeded = conn
                .query_row("PRAGMA user_version", [], |r| r.get(0))
                .map_err(|e| e.to_string())?;
            conn.execute_batch("PRAGMA user_version = 1")
                .map_err(|e| e.to_string())?;
            (count, seeded)
        };

        if preset_count == 0 && seeded == 0 {
            for preset in default_presets() {
                self.save_preset(&preset)?;
            }
        }
        Ok(())
    }

    pub fn add_account(&self, input: NewAccountInput) -> Result<AccountProfile, String> {
        let id = format!(
            "{}_{}",
            input.platform.as_str(),
            &Uuid::new_v4().to_string()[..8]
        );
        let profile_dir_path = self.base_data_dir.join("profiles").join(&id);
        std::fs::create_dir_all(&profile_dir_path).map_err(|e| e.to_string())?;

        let cli_cmd = input
            .cli_command
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| input.platform.default_cli().to_string());
        let web_url = input
            .web_url
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| input.platform.default_url().to_string());

        let acc = AccountProfile {
            id: id.clone(),
            label: input.label.trim().to_string(),
            account_hint: input.account_hint.trim().to_string(),
            platform: input.platform,
            mode: input.mode,
            cli_command: cli_cmd,
            web_url,
            profile_dir: profile_dir_path.to_string_lossy().to_string(),
            priority: input.priority,
            enabled: true,
            cooldown_until: None,
            last_error: None,
        };

        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO accounts (id, label, account_hint, platform, mode, cli_command, web_url, profile_dir, priority, enabled, cooldown_until, last_error)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 1, NULL, NULL)",
            params![
                acc.id,
                acc.label,
                acc.account_hint,
                acc.platform.as_str(),
                acc.mode.as_str(),
                acc.cli_command,
                acc.web_url,
                acc.profile_dir,
                acc.priority,
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(acc)
    }

    pub fn list_accounts(&self) -> Result<Vec<AccountProfile>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, label, account_hint, platform, mode, cli_command, web_url, profile_dir, priority, enabled, cooldown_until, last_error
                 FROM accounts ORDER BY platform ASC, priority ASC, label ASC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                let p_str: String = row.get(3)?;
                let m_str: String = row.get(4)?;
                let enabled_i: i32 = row.get(9)?;
                Ok(AccountProfile {
                    id: row.get(0)?,
                    label: row.get(1)?,
                    account_hint: row.get(2)?,
                    platform: PlatformKind::from_str_lossy(&p_str),
                    mode: ConnectionMode::from_str_lossy(&m_str),
                    cli_command: row.get(5)?,
                    web_url: row.get(6)?,
                    profile_dir: row.get(7)?,
                    priority: row.get(8)?,
                    enabled: enabled_i != 0,
                    cooldown_until: row.get(10)?,
                    last_error: row.get(11)?,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    pub fn toggle_account_mode(&self, id: &str, mode: ConnectionMode) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE accounts SET mode = ?1 WHERE id = ?2",
            params![mode.as_str(), id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn toggle_account_enabled(&self, id: &str, enabled: bool) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE accounts SET enabled = ?1 WHERE id = ?2",
            params![if enabled { 1 } else { 0 }, id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_account(&self, id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM accounts WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn set_account_cooldown(
        &self,
        id: &str,
        cooldown_secs: i64,
        reason: &str,
    ) -> Result<(), String> {
        let until = Utc::now().timestamp() + cooldown_secs;
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE accounts SET cooldown_until = ?1, last_error = ?2 WHERE id = ?3",
            params![until, reason, id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn clear_account_cooldown(&self, id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE accounts SET cooldown_until = NULL, last_error = NULL WHERE id = ?1",
            params![id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn save_preset(&self, preset: &WorkflowPreset) -> Result<(), String> {
        let steps_json = serde_json::to_string(&preset.steps).map_err(|e| e.to_string())?;
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT OR REPLACE INTO presets (id, name, description, steps_json) VALUES (?1, ?2, ?3, ?4)",
            params![preset.id, preset.name, preset.description, steps_json],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_preset(&self, id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM presets WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM schedules WHERE preset_id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn list_presets(&self) -> Result<Vec<WorkflowPreset>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare("SELECT id, name, description, steps_json FROM presets ORDER BY id ASC")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                let s_json: String = row.get(3)?;
                let steps: Vec<StepTemplate> = serde_json::from_str(&s_json).unwrap_or_default();
                Ok(WorkflowPreset {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    description: row.get(2)?,
                    steps,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    pub fn create_run(
        &self,
        goal: &str,
        workspace_dir: &Path,
        preset: &WorkflowPreset,
        dry_run: bool,
    ) -> Result<WorkflowRun, String> {
        let run_id = format!("run_{}", &Uuid::new_v4().to_string()[..8]);
        let now = Local::now().format("%H:%M:%S %d/%m/%Y").to_string();

        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        // Lỗi giữa chừng thì hủy cả phiên, không để lại phiên mồ côi
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO runs (id, goal, workspace_dir, preset_name, dry_run, status, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 'running', ?6)",
            params![
                run_id,
                goal,
                workspace_dir.to_string_lossy().to_string(),
                preset.name,
                if dry_run { 1 } else { 0 },
                now,
            ],
        )
        .map_err(|e| e.to_string())?;

        let mut tasks = Vec::new();
        for (idx, step) in preset.steps.iter().enumerate() {
            let task_id = format!("{}_{}", run_id, step.step_key);
            let prompt = step.prompt_template.replace("{{GOAL}}", goal);
            let pref_json =
                serde_json::to_string(&step.preferred_platforms).map_err(|e| e.to_string())?;
            let dep_json = serde_json::to_string(&step.depends_on).map_err(|e| e.to_string())?;

            tx.execute(
                "INSERT INTO tasks (id, run_id, ord, step_key, title, role_name, preferred_platforms_json, depends_on_json, target_file, expects_download, status, prompt_payload, output_files_json, updated_at, assigned_account_id, allow_commands, collect_downloads)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'pending', ?11, '[]', ?12, ?13, ?14, ?15)",
                params![
                    task_id,
                    run_id,
                    idx as i32,
                    step.step_key,
                    step.title,
                    step.role_name,
                    pref_json,
                    dep_json,
                    step.target_file,
                    if step.expects_download { 1 } else { 0 },
                    prompt,
                    now,
                    step.main_account_id, // tài khoản chính của bước, lúc chưa chạy
                    step.allow_commands as i32,
                    step.collect_downloads as i32,
                ],
            )
            .map_err(|e| e.to_string())?;

            tasks.push(TaskNode {
                id: task_id,
                run_id: run_id.clone(),
                step_key: step.step_key.clone(),
                title: step.title.clone(),
                role_name: step.role_name.clone(),
                preferred_platforms: step.preferred_platforms.clone(),
                depends_on: step.depends_on.clone(),
                target_file: step.target_file.clone(),
                expects_download: step.expects_download,
                allow_commands: step.allow_commands,
                collect_downloads: step.collect_downloads,
                status: TaskStatus::Pending,
                assigned_account_id: step.main_account_id.clone(),
                assigned_account_label: None,
                assigned_mode: None,
                prompt_payload: prompt,
                handoff: None,
                output_files: vec![],
                error_note: None,
                updated_at: now.clone(),
            });
        }

        tx.commit().map_err(|e| e.to_string())?;

        Ok(WorkflowRun {
            id: run_id,
            goal: goal.to_string(),
            workspace_dir: workspace_dir.to_string_lossy().to_string(),
            preset_name: preset.name.clone(),
            dry_run,
            status: "running".into(),
            created_at: now,
            tasks,
        })
    }

    pub fn update_task(&self, task: &TaskNode) -> Result<(), String> {
        let now = Local::now().format("%H:%M:%S").to_string();
        let handoff_json = task
            .handoff
            .as_ref()
            .and_then(|h| serde_json::to_string(h).ok());
        let files_json = serde_json::to_string(&task.output_files).unwrap_or_else(|_| "[]".into());
        let mode_str = task.assigned_mode.map(|m| m.as_str().to_string());

        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE tasks SET status = ?1, assigned_account_id = ?2, assigned_account_label = ?3,
             assigned_mode = ?4, prompt_payload = ?5, handoff_json = ?6, output_files_json = ?7,
             error_note = ?8, updated_at = ?9 WHERE id = ?10",
            params![
                task.status.as_str(),
                task.assigned_account_id,
                task.assigned_account_label,
                mode_str,
                task.prompt_payload,
                handoff_json,
                files_json,
                task.error_note,
                now,
                task.id,
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn update_run_status(&self, run_id: &str, status: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE runs SET status = ?1 WHERE id = ?2",
            params![status, run_id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_run(&self, run_id: &str) -> Result<Option<WorkflowRun>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut run_stmt = conn
            .prepare("SELECT id, goal, workspace_dir, preset_name, dry_run, status, created_at FROM runs WHERE id = ?1")
            .map_err(|e| e.to_string())?;

        let mut run_rows = run_stmt.query(params![run_id]).map_err(|e| e.to_string())?;
        let Some(row) = run_rows.next().map_err(|e| e.to_string())? else {
            return Ok(None);
        };

        let dry_i: i32 = row.get(4).unwrap_or(0);
        let mut run = WorkflowRun {
            id: row.get(0).map_err(|e| e.to_string())?,
            goal: row.get(1).map_err(|e| e.to_string())?,
            workspace_dir: row.get(2).map_err(|e| e.to_string())?,
            preset_name: row.get(3).map_err(|e| e.to_string())?,
            dry_run: dry_i != 0,
            status: row.get(5).map_err(|e| e.to_string())?,
            created_at: row.get(6).map_err(|e| e.to_string())?,
            tasks: Vec::new(),
        };
        drop(run_rows);
        drop(run_stmt);

        let mut t_stmt = conn
            .prepare(
                "SELECT id, run_id, step_key, title, role_name, preferred_platforms_json, depends_on_json,
                 target_file, expects_download, status, assigned_account_id, assigned_account_label,
                 assigned_mode, prompt_payload, handoff_json, output_files_json, error_note, updated_at,
                 allow_commands, collect_downloads
                 FROM tasks WHERE run_id = ?1 ORDER BY ord ASC",
            )
            .map_err(|e| e.to_string())?;
        let t_rows = t_stmt
            .query_map(params![run_id], |r| {
                let pref_s: String = r.get(5)?;
                let dep_s: String = r.get(6)?;
                let exp_i: i32 = r.get(8)?;
                let st_s: String = r.get(9)?;
                let mode_opt: Option<String> = r.get(12)?;
                let handoff_opt: Option<String> = r.get(14)?;
                let files_s: String = r.get(15)?;
                Ok(TaskNode {
                    id: r.get(0)?,
                    run_id: r.get(1)?,
                    step_key: r.get(2)?,
                    title: r.get(3)?,
                    role_name: r.get(4)?,
                    preferred_platforms: serde_json::from_str(&pref_s).unwrap_or_default(),
                    depends_on: serde_json::from_str(&dep_s).unwrap_or_default(),
                    target_file: r.get(7)?,
                    expects_download: exp_i != 0,
                    allow_commands: r.get::<_, i32>(18)? != 0,
                    collect_downloads: r.get::<_, i32>(19)? != 0,
                    status: TaskStatus::from_str_lossy(&st_s),
                    assigned_account_id: r.get(10)?,
                    assigned_account_label: r.get(11)?,
                    assigned_mode: mode_opt.map(|m| ConnectionMode::from_str_lossy(&m)),
                    prompt_payload: r.get(13)?,
                    handoff: handoff_opt.and_then(|s| serde_json::from_str(&s).ok()),
                    output_files: serde_json::from_str(&files_s).unwrap_or_default(),
                    error_note: r.get(16)?,
                    updated_at: r.get(17)?,
                })
            })
            .map_err(|e| e.to_string())?;
        for tr in t_rows {
            run.tasks.push(tr.map_err(|e| e.to_string())?);
        }
        Ok(Some(run))
    }

    pub fn running_run_ids(&self) -> Result<Vec<String>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare("SELECT id FROM runs WHERE status = 'running'")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    pub fn has_running_run_in(&self, workspace_dir: &str) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM runs WHERE status = 'running' AND workspace_dir = ?1)",
            params![workspace_dir],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())
    }

    pub fn list_schedules(&self) -> Result<Vec<Schedule>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, goal, workspace_dir, preset_id, dry_run, next_run_at, every_seconds, runs_left, last_note
                 FROM schedules ORDER BY (runs_left = 0), next_run_at",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(Schedule {
                    id: r.get(0)?,
                    goal: r.get(1)?,
                    workspace_dir: r.get(2)?,
                    preset_id: r.get(3)?,
                    dry_run: r.get(4)?,
                    next_run_at: r.get(5)?,
                    every_seconds: r.get(6)?,
                    runs_left: r.get(7)?,
                    last_note: r.get(8)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    pub fn add_schedule(&self, s: &Schedule) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO schedules (id, goal, workspace_dir, preset_id, dry_run, next_run_at, every_seconds, runs_left)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                Uuid::new_v4().to_string(),
                s.goal.trim(),
                s.workspace_dir.trim(),
                s.preset_id,
                s.dry_run,
                s.next_run_at,
                s.every_seconds,
                s.runs_left
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn update_schedule(&self, s: &Schedule) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE schedules SET next_run_at = ?1, runs_left = ?2, last_note = ?3 WHERE id = ?4",
            params![s.next_run_at, s.runs_left, s.last_note, s.id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_schedule(&self, id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM schedules WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn latest_run(&self) -> Result<Option<WorkflowRun>, String> {
        let latest_id: Option<String> = {
            let conn = self.conn.lock().map_err(|e| e.to_string())?;
            let mut stmt = conn
                .prepare("SELECT id FROM runs ORDER BY rowid DESC LIMIT 1")
                .map_err(|e| e.to_string())?;
            let mut rows = stmt.query([]).map_err(|e| e.to_string())?;
            if let Some(r) = rows.next().map_err(|e| e.to_string())? {
                Some(r.get(0).map_err(|e| e.to_string())?)
            } else {
                None
            }
        };
        match latest_id {
            Some(id) => self.get_run(&id),
            None => Ok(None),
        }
    }

    pub fn record_failover(
        &self,
        run_id: &str,
        task_title: &str,
        from_acc: &str,
        to_acc: &str,
        reason: &str,
    ) -> Result<FailoverEvent, String> {
        let ev = FailoverEvent {
            id: Uuid::new_v4().to_string(),
            run_id: run_id.to_string(),
            task_title: task_title.to_string(),
            from_account: from_acc.to_string(),
            to_account: to_acc.to_string(),
            reason: reason.to_string(),
            created_at: Local::now().format("%H:%M:%S").to_string(),
        };
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO failover_events (id, run_id, task_title, from_account, to_account, reason, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                ev.id,
                ev.run_id,
                ev.task_title,
                ev.from_account,
                ev.to_account,
                ev.reason,
                ev.created_at
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(ev)
    }

    pub fn list_failover_events(&self) -> Result<Vec<FailoverEvent>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, run_id, task_title, from_account, to_account, reason, created_at
                 FROM failover_events ORDER BY rowid DESC LIMIT 40",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(FailoverEvent {
                    id: r.get(0)?,
                    run_id: r.get(1)?,
                    task_title: r.get(2)?,
                    from_account: r.get(3)?,
                    to_account: r.get(4)?,
                    reason: r.get(5)?,
                    created_at: r.get(6)?,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }
}

pub fn default_presets() -> Vec<WorkflowPreset> {
    vec![
        WorkflowPreset {
            id: "preset_music_media_7ai".into(),
            name: "1. Sản Xuất Nhạc & Dựng Web Phát Nhạc (Phối hợp 7 AI)".into(),
            description: "ChatGPT/DeepSeek lên concept -> Claude/Gemini viết lời & Style -> Suno/Muse tạo nhạc (tự gom file .mp3) -> Antigravity dựng Web Player.".into(),
            steps: vec![
                StepTemplate {
                    step_key: "concept".into(),
                    title: "Lên Concept Chủ Đề & Cấu Trúc Cảm Xúc".into(),
                    role_name: "Đạo diễn Sáng tạo".into(),
                    preferred_platforms: vec![PlatformKind::ChatGpt, PlatformKind::DeepSeek, PlatformKind::Gemini],
                    depends_on: vec![],
                    prompt_template: "Hãy xây dựng concept bài hát/dự án âm nhạc cho mục tiêu: {{GOAL}}. Trả về JSON gồm các trường: summary, title_suggestion, style_tags, main_content.".into(),
                    target_file: Some("01-concept.md".into()),
                    expects_download: false,
                    main_account_id: None,
                    allow_commands: false,
                    collect_downloads: false,
                },
                StepTemplate {
                    step_key: "lyrics_style".into(),
                    title: "Sáng Tác Lời [Verse/Chorus] & Thẻ Style Nhạc".into(),
                    role_name: "Nhạc sĩ & Phối khí Prompt".into(),
                    preferred_platforms: vec![PlatformKind::Claude, PlatformKind::Gemini, PlatformKind::ChatGpt],
                    depends_on: vec!["concept".into()],
                    prompt_template: "Dựa trên concept trước đó cho '{{GOAL}}', hãy viết lời bài hát hoàn chỉnh có chia [Intro], [Verse], [Chorus], [Outro] và chuỗi thẻ Style of Music tiếng Anh chuẩn cho Suno/Muse. Xuất JSON: summary, title_suggestion, style_tags, main_content.".into(),
                    target_file: Some("02-loi-bai-hat-va-style.md".into()),
                    expects_download: false,
                    main_account_id: None,
                    allow_commands: false,
                    collect_downloads: false,
                },
                StepTemplate {
                    step_key: "suno_audio".into(),
                    title: "Tạo Bản Nhạc Trên Suno Pro / Muse & Thu Gom File".into(),
                    role_name: "Nhà sản xuất Âm thanh".into(),
                    preferred_platforms: vec![PlatformKind::Suno, PlatformKind::Muse],
                    depends_on: vec!["lyrics_style".into()],
                    prompt_template: "Sử dụng lời bài hát và Style tags từ bước trước để tạo và tải xuống file nhạc (.mp3 / .wav) cho '{{GOAL}}'.".into(),
                    target_file: None,
                    expects_download: true,
                    main_account_id: None,
                    allow_commands: false,
                    collect_downloads: false,
                },
                StepTemplate {
                    step_key: "web_player".into(),
                    title: "Dựng Trang Web Trình Phát Nhạc & Lời Đồng Bộ".into(),
                    role_name: "Kỹ sư Phần mềm Chính".into(),
                    preferred_platforms: vec![PlatformKind::Antigravity, PlatformKind::Claude, PlatformKind::Gemini],
                    depends_on: vec!["lyrics_style".into(), "suno_audio".into()],
                    prompt_template: "Tạo trang giao diện HTML/CSS/JS phát nhạc hiện đại trong thư mục dự án, hiển thị lời bài hát và kết nối file nhạc vừa tải về cho '{{GOAL}}'.".into(),
                    target_file: Some("index-music-player.html".into()),
                    expects_download: false,
                    main_account_id: None,
                    allow_commands: false,
                    collect_downloads: false,
                },
            ],
        },
        WorkflowPreset {
            id: "preset_dev_team".into(),
            name: "2. Đội Kỹ Sư Lập Trình & Kiểm Thử Đa AI".into(),
            description: "Claude/Gemini thiết kế kiến trúc -> Antigravity & ChatGPT chia việc viết code song song có khóa file -> Gemini/DeepSeek nghiệm thu QA.".into(),
            steps: vec![
                StepTemplate {
                    step_key: "architecture".into(),
                    title: "Phân Tích Yêu Cầu & Thiết Kế Kiến Trúc".into(),
                    role_name: "Kiến trúc sư Trưởng".into(),
                    preferred_platforms: vec![PlatformKind::Claude, PlatformKind::Gemini, PlatformKind::ChatGpt],
                    depends_on: vec![],
                    prompt_template: "Thiết kế kiến trúc chi tiết và danh sách module cần làm cho yêu cầu: {{GOAL}}. Xuất JSON gồm summary, title_suggestion, style_tags, main_content.".into(),
                    target_file: Some("01-kien-truc.md".into()),
                    expects_download: false,
                    main_account_id: None,
                    allow_commands: false,
                    collect_downloads: false,
                },
                StepTemplate {
                    step_key: "core_code".into(),
                    title: "Xây Dựng Mã Nguồn Nghiệp Vụ Cốt Lõi".into(),
                    role_name: "Kỹ sư Lõi & Hệ thống".into(),
                    preferred_platforms: vec![PlatformKind::Antigravity, PlatformKind::Claude, PlatformKind::ChatGpt],
                    depends_on: vec!["architecture".into()],
                    prompt_template: "Triển khai phần logic cốt lõi dựa trên bản kiến trúc cho: {{GOAL}}.".into(),
                    target_file: Some("02-ket-qua-code.md".into()),
                    expects_download: false,
                    main_account_id: None,
                    allow_commands: false,
                    collect_downloads: false,
                },
                StepTemplate {
                    step_key: "qa_audit".into(),
                    title: "Kiểm Thử Chéo, Bảo Mật & Nghiệm Thu".into(),
                    role_name: "Chuyên gia Kiểm thử QA".into(),
                    preferred_platforms: vec![PlatformKind::Gemini, PlatformKind::DeepSeek, PlatformKind::Claude],
                    depends_on: vec!["core_code".into()],
                    prompt_template: "Rà soát lỗi logic, hiệu năng và bảo mật cho kết quả vừa xây dựng của yêu cầu: {{GOAL}}.".into(),
                    target_file: Some("03-bao-cao-kiem-thu.md".into()),
                    expects_download: false,
                    main_account_id: None,
                    allow_commands: false,
                    collect_downloads: false,
                },
            ],
        },
        WorkflowPreset {
            id: "preset_research_content".into(),
            name: "3. Đội Nghiên Cứu Đa Chiều & Biên Tập Nội Dung".into(),
            description: "Gemini & DeepSeek nghiên cứu 2 nhánh song song -> Claude biên tập chuyên sâu -> ChatGPT hoàn thiện bản xuất bản.".into(),
            steps: vec![
                StepTemplate {
                    step_key: "research_facts".into(),
                    title: "Thu Thập Dữ Liệu & Khung Kiến Thức Toàn Diện".into(),
                    role_name: "Chuyên viên Nghiên cứu".into(),
                    preferred_platforms: vec![PlatformKind::Gemini, PlatformKind::ChatGpt],
                    depends_on: vec![],
                    prompt_template: "Nghiên cứu dữ liệu toàn diện, số liệu và các luận điểm chính cho chủ đề: {{GOAL}}.".into(),
                    target_file: Some("01-du-lieu-nghien-cuu.md".into()),
                    expects_download: false,
                    main_account_id: None,
                    allow_commands: false,
                    collect_downloads: false,
                },
                StepTemplate {
                    step_key: "counter_angle".into(),
                    title: "Phân Tích Phản Biện & Góc Nhìn Khác Biệt".into(),
                    role_name: "Chuyên gia Phản biện".into(),
                    preferred_platforms: vec![PlatformKind::DeepSeek, PlatformKind::Claude, PlatformKind::Gemini],
                    depends_on: vec![],
                    prompt_template: "Đưa ra các góc nhìn phản biện sắc sảo, rủi ro thường bị bỏ sót cho chủ đề: {{GOAL}}.".into(),
                    target_file: Some("02-goc-nhin-phan-bien.md".into()),
                    expects_download: false,
                    main_account_id: None,
                    allow_commands: false,
                    collect_downloads: false,
                },
                StepTemplate {
                    step_key: "final_article".into(),
                    title: "Tổng Hợp & Biên Tập Tài Liệu Hoàn Chỉnh".into(),
                    role_name: "Tổng Biên tập".into(),
                    preferred_platforms: vec![PlatformKind::Claude, PlatformKind::ChatGpt, PlatformKind::Gemini],
                    depends_on: vec!["research_facts".into(), "counter_angle".into()],
                    prompt_template: "Kết hợp dữ liệu nghiên cứu và góc nhìn phản biện để viết bản tài liệu xuất sắc nhất cho: {{GOAL}}.".into(),
                    target_file: Some("03-tai-lieu-hoan-chinh.md".into()),
                    expects_download: false,
                    main_account_id: None,
                    allow_commands: false,
                    collect_downloads: false,
                },
            ],
        },
    ]
}
