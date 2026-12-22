import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import type {
  AccountProfile,
  CliDetectionStatus,
  ConnectionMode,
  FailoverEvent,
  NewAccountInput,
  ResourceSnapshot,
  Schedule,
  WorkflowPreset,
  WorkflowRun,
} from "./types";

const isTauriRuntime = (): boolean =>
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

async function callBackend<T>(
  cmd: string,
  args?: Record<string, unknown>
): Promise<T> {
  if (isTauriRuntime()) {
    return invoke<T>(cmd, args);
  }
  const resp = await fetch("/api/rpc", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ cmd, args: args ?? {} }),
  });
  const payload = await resp.json();
  if (!resp.ok || !payload.ok) {
    throw new Error(payload.error || `Lỗi gọi lệnh ${cmd}`);
  }
  return payload.data as T;
}

export async function subscribeHubEvents(handlers: {
  onStateChanged: () => void;
  onFailover: (ev: FailoverEvent) => void;
}): Promise<() => void> {
  if (isTauriRuntime()) {
    const u1 = await listen<string>("hub-state-changed", () =>
      handlers.onStateChanged()
    );
    const u2 = await listen<FailoverEvent>("hub-failover", (ev) =>
      handlers.onFailover(ev.payload)
    );
    return () => {
      u1();
      u2();
    };
  }

  const es = new EventSource("/api/events");
  es.addEventListener("hub-state-changed", () => handlers.onStateChanged());
  es.addEventListener("hub-failover", (e: MessageEvent) => {
    try {
      const parsed = JSON.parse(e.data) as FailoverEvent;
      handlers.onFailover(parsed);
    } catch {}
  });
  return () => es.close();
}

export const api = {
  getAccounts: () => callBackend<AccountProfile[]>("get_accounts"),
  addAccount: (input: NewAccountInput) =>
    callBackend<AccountProfile>("add_account", { input }),
  toggleAccountMode: (id: string, mode: ConnectionMode) =>
    callBackend<void>("toggle_account_mode", { id, mode }),
  toggleAccountEnabled: (id: string, enabled: boolean) =>
    callBackend<void>("toggle_account_enabled", { id, enabled }),
  deleteAccount: (id: string) => callBackend<void>("delete_account", { id }),
  clearCooldown: (id: string) => callBackend<void>("clear_cooldown", { id }),
  openAccountLogin: (id: string) =>
    callBackend<string>("open_account_login", { id }),
  wakeWebAccount: (id: string) =>
    callBackend<string>("wake_web_account", { id }),
  hibernateWebAccount: (id: string) =>
    callBackend<boolean>("hibernate_web_account", { id }),
  hibernateAllWeb: () => callBackend<number>("hibernate_all_web"),
  detectClis: () => callBackend<CliDetectionStatus[]>("detect_clis"),
  getPresets: () => callBackend<WorkflowPreset[]>("get_presets"),
  deletePreset: (id: string) => callBackend<void>("delete_preset", { id }),
  saveCustomPreset: (preset: WorkflowPreset) =>
    callBackend<void>("save_custom_preset", { preset }),
  getDefaultWorkspace: () => callBackend<string>("get_default_workspace"),
  startWorkflow: (params: {
    goal: string;
    workspaceDir: string;
    presetId: string;
    dryRun: boolean;
    simulateFailover: boolean;
  }) =>
    callBackend<WorkflowRun>("start_workflow", {
      goal: params.goal,
      workspaceDir: params.workspaceDir,
      presetId: params.presetId,
      dryRun: params.dryRun,
      simulateFailover: params.simulateFailover,
    }),
  getSchedules: () => callBackend<Schedule[]>("get_schedules"),
  addSchedule: (schedule: Schedule) =>
    callBackend<void>("add_schedule", { schedule }),
  deleteSchedule: (id: string) => callBackend<void>("delete_schedule", { id }),
  getLatestRun: () => callBackend<WorkflowRun | null>("get_latest_run"),
  getRunById: (runId: string) =>
    callBackend<WorkflowRun | null>("get_run_by_id", { runId }),
  getRunningRuns: () => callBackend<WorkflowRun[]>("get_running_runs"),
  cancelRun: (runId: string) => callBackend<void>("cancel_run", { runId }),
  resumeRun: (runId: string) => callBackend<void>("resume_run", { runId }),
  shareHandoffFile: (runId: string, taskId: string, action: "copy" | "show") =>
    callBackend<string>("share_handoff_file", { runId, taskId, action }),
  completeWebStep: (
    runId: string,
    taskId: string,
    notes: string | null,
    hibernate: boolean
  ) =>
    callBackend<void>("complete_web_step", {
      runId,
      taskId,
      notes,
      hibernate,
    }),
  switchExhaustedWebAccount: (runId: string, taskId: string) =>
    callBackend<void>("switch_exhausted_web_account", { runId, taskId }),
  getFailoverEvents: () => callBackend<FailoverEvent[]>("get_failover_events"),
  getResourceSnapshot: () =>
    callBackend<ResourceSnapshot>("get_resource_snapshot"),

  pickFolder: async (currentPath?: string): Promise<string | null> => {
    if (isTauriRuntime()) {
      const selected = await open({
        directory: true,
        multiple: false,
        defaultPath: currentPath || undefined,
        title: "Chọn thư mục làm việc an toàn cho Đội Ngũ AI",
      });
      return typeof selected === "string" ? selected : null;
    }
    return callBackend<string | null>("pick_folder", { currentPath });
  },
};
