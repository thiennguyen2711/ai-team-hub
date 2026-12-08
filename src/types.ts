export type PlatformKind =
  | "antigravity"
  | "claude"
  | "gemini"
  | "chatgpt"
  | "deepseek"
  | "muse"
  | "suno";

export type ConnectionMode = "cli" | "web_isolated";

export type TaskStatus =
  | "pending"
  | "running"
  | "waiting_web"
  | "done"
  | "failed";

export interface AccountProfile {
  id: string;
  label: string;
  account_hint: string;
  platform: PlatformKind;
  mode: ConnectionMode;
  cli_command: string;
  web_url: string;
  profile_dir: string;
  priority: number;
  enabled: boolean;
  cooldown_until: number | null;
  last_error: string | null;
}

export interface NewAccountInput {
  label: string;
  account_hint: string;
  platform: PlatformKind;
  mode: ConnectionMode;
  cli_command?: string;
  web_url?: string;
  priority: number;
}

export interface StepTemplate {
  step_key: string;
  title: string;
  role_name: string;
  preferred_platforms: PlatformKind[];
  depends_on: string[];
  prompt_template: string;
  target_file: string | null;
  expects_download: boolean;
  main_account_id?: string | null;
  allow_commands?: boolean;
  collect_downloads?: boolean;
}

export interface WorkflowPreset {
  id: string;
  name: string;
  description: string;
  steps: StepTemplate[];
}

export interface HandoffPacket {
  summary: string;
  title_suggestion: string;
  style_tags: string;
  main_content: string;
  artifacts: string[];
}

export interface TaskNode {
  id: string;
  run_id: string;
  step_key: string;
  title: string;
  role_name: string;
  preferred_platforms: PlatformKind[];
  depends_on: string[];
  target_file: string | null;
  expects_download: boolean;
  allow_commands?: boolean;
  collect_downloads?: boolean;
  status: TaskStatus;
  assigned_account_id: string | null;
  assigned_account_label: string | null;
  assigned_mode: ConnectionMode | null;
  prompt_payload: string;
  handoff: HandoffPacket | null;
  output_files: string[];
  error_note: string | null;
  updated_at: string;
}

export interface WorkflowRun {
  id: string;
  goal: string;
  workspace_dir: string;
  preset_name: string;
  dry_run: boolean;
  status: string;
  created_at: string;
  tasks: TaskNode[];
}

export interface FailoverEvent {
  id: string;
  run_id: string;
  task_title: string;
  from_account: string;
  to_account: string;
  reason: string;
  created_at: string;
}

export interface ResourceSnapshot {
  app_ram_mb: number;
  active_cli_workers: number;
  awake_webviews: number;
  awake_webview_labels: string[];
  total_failovers: number;
  max_parallel_workers: number;
}

export interface CliDetectionStatus {
  platform: PlatformKind;
  command: string;
  installed: boolean;
  resolved_path: string | null;
}

export const PLATFORM_META: Record<
  PlatformKind,
  { name: string; color: string; supportsCli: boolean; defaultUrl: string }
> = {
  antigravity: {
    name: "Antigravity",
    color: "#38bdf8",
    supportsCli: true,
    defaultUrl: "https://antigravity.google",
  },
  claude: {
    name: "Claude",
    color: "#f97316",
    supportsCli: true,
    defaultUrl: "https://claude.ai/new",
  },
  gemini: {
    name: "Gemini",
    color: "#60a5fa",
    supportsCli: true,
    defaultUrl: "https://gemini.google.com/app",
  },
  chatgpt: {
    name: "ChatGPT",
    color: "#10b981",
    supportsCli: true,
    defaultUrl: "https://chatgpt.com",
  },
  deepseek: {
    name: "DeepSeek",
    color: "#818cf8",
    supportsCli: false,
    defaultUrl: "https://chat.deepseek.com",
  },
  suno: {
    name: "Suno",
    color: "#f43f5e",
    supportsCli: false,
    defaultUrl: "https://suno.com/create",
  },
  muse: {
    name: "Muse",
    color: "#c084fc",
    supportsCli: false,
    defaultUrl: "https://www.muse.ai",
  },
};

export interface Schedule {
  id?: string;
  goal: string;
  workspace_dir: string;
  preset_id: string;
  dry_run: boolean;
  next_run_at: number;
  every_seconds: number;
  runs_left: number;
  last_note?: string | null;
}
