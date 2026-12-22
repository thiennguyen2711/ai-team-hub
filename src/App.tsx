import { useEffect, useState } from "preact/hooks";
import { api, subscribeHubEvents } from "./api";
import {
  PLATFORM_META,
  type AccountProfile,
  type CliDetectionStatus,
  type ConnectionMode,
  type FailoverEvent,
  type PlatformKind,
  type ResourceSnapshot,
  type Schedule,
  type StepTemplate,
  type TaskNode,
  type WorkflowPreset,
  type WorkflowRun,
} from "./types";

type ActiveTab = "board" | "accounts" | "presets";

const SAMPLE_GOALS = [
  "Sáng tác ca khúc Synth-Pop 'Bứt Phá Giới Hạn' cho phòng Gym & dựng trang Web phát nhạc",
  "Thiết kế kiến trúc, viết code và kiểm thử bảo mật cho hệ thống Quản lý Hội Viên",
  "Nghiên cứu đa chiều và biên tập báo cáo chiến lược ứng dụng AI tự động hóa doanh nghiệp",
];

export function App() {
  const [tab, setTab] = useState<ActiveTab>("board");
  const [accounts, setAccounts] = useState<AccountProfile[]>([]);
  const [presets, setPresets] = useState<WorkflowPreset[]>([]);
  const [clis, setClis] = useState<CliDetectionStatus[]>([]);
  const [currentRun, setCurrentRun] = useState<WorkflowRun | null>(null);
  const [runningRuns, setRunningRuns] = useState<WorkflowRun[]>([]);
  const [failovers, setFailovers] = useState<FailoverEvent[]>([]);
  const [resources, setResources] = useState<ResourceSnapshot | null>(null);

  // Form Giao việc
  const [goal, setGoal] = useState<string>(SAMPLE_GOALS[0]);
  const [workspaceDir, setWorkspaceDir] = useState<string>("");
  const [selectedPresetId, setSelectedPresetId] = useState<string>(
    "preset_music_media_7ai"
  );
  // Mặc định chạy thật: quên bỏ tick diễn tập thì ra kết quả mẫu mà tưởng thật
  const [dryRun, setDryRun] = useState<boolean>(false);
  const [simulateFailover, setSimulateFailover] = useState<boolean>(false);
  const [webNotes, setWebNotes] = useState<Record<string, string>>({});
  const [schedules, setSchedules] = useState<Schedule[]>([]);
  const [scheduleKind, setScheduleKind] = useState<"once" | "hour" | "day" | "times">("once");
  const [scheduleTimes, setScheduleTimes] = useState<string[]>(["09:00", "19:00"]);
  const [scheduleAt, setScheduleAt] = useState<string>("");
  const [scheduleEvery, setScheduleEvery] = useState<number>(1);
  const [scheduleRuns, setScheduleRuns] = useState<number>(3);
  const [inspectedTask, setInspectedTask] = useState<TaskNode | null>(null);
  const [toast, setToast] = useState<string | null>(null);

  // Form Thêm tài khoản
  const [newLabel, setNewLabel] = useState<string>("");
  const [newHint, setNewHint] = useState<string>("");
  const [newPlatform, setNewPlatform] = useState<PlatformKind>("gemini");
  const [newMode, setNewMode] = useState<ConnectionMode>("cli");
  const [newUrl, setNewUrl] = useState<string>("");
  const [newPriority, setNewPriority] = useState<number>(2);

  // Form Tạo quy trình mới
  const [customName, setCustomName] = useState<string>("");
  const [customDesc, setCustomDesc] = useState<string>("");
  const [step1Platform, setStep1Platform] = useState<PlatformKind>("gemini");
  const [step2Platform, setStep2Platform] = useState<PlatformKind>("claude");
  const [step3Platform, setStep3Platform] =
    useState<PlatformKind>("antigravity");

  const showToast = (msg: string) => {
    setToast(msg);
    window.setTimeout(() => {
      setToast((prev) => (prev === msg ? null : prev));
    }, 3600);
  };

  const refreshAll = async () => {
    try {
      const [accs, prs, latest, evs, snap, schs, running] = await Promise.all([
        api.getAccounts(),
        api.getPresets(),
        api.getLatestRun(),
        api.getFailoverEvents(),
        api.getResourceSnapshot(),
        api.getSchedules(),
        api.getRunningRuns(),
      ]);
      setRunningRuns(running);
      setSchedules(schs);
      setAccounts(accs);
      const sorted = [...prs].sort((a, b) =>
        a.name.localeCompare(b.name, "vi", { numeric: true })
      );
      setPresets(sorted);
      // Quy trình đang chọn bị xóa thì chọn quy trình đầu còn lại
      setSelectedPresetId((cur) =>
        sorted.some((p) => p.id === cur) ? cur : (sorted[0]?.id ?? "")
      );
      if (latest) setCurrentRun(latest);
      setFailovers(evs);
      setResources(snap);
    } catch (err) {
      console.error(err);
    }
  };

  // Mỗi tab mở từ đầu trang, không giữ vị trí cuộn của tab trước
  useEffect(() => {
    document.querySelector(".main-area")?.scrollTo(0, 0);
  }, [tab]);

  // Mỗi quy trình dùng thư mục của lịch hẹn giờ của nó (nơi có brief, khung ảnh...), không có lịch thì thư mục chạy lần trước
  const hasSchedules = schedules.length > 0;
  useEffect(() => {
    const saved =
      schedules.find((s) => s.preset_id === selectedPresetId)?.workspace_dir ||
      localStorage.getItem(`ws:${selectedPresetId}`);
    if (saved) setWorkspaceDir(saved);
  }, [selectedPresetId, hasSchedules]);

  useEffect(() => {
    api.getDefaultWorkspace().then((dir) => setWorkspaceDir((prev) => prev || dir));
    api.detectClis().then((list) => setClis(list));
    refreshAll();

    let cleanupEvents: (() => void) | null = null;
    subscribeHubEvents({
      onStateChanged: () => {
        refreshAll();
      },
      onFailover: (ev) => {
        showToast(
          `Tự chuyển tài khoản: ${ev.from_account} ➔ ${ev.to_account}`
        );
        refreshAll();
      },
    }).then((fn) => {
      cleanupEvents = fn;
    });

    const timer = window.setInterval(() => {
      api
        .getResourceSnapshot()
        .then(setResources)
        .catch(() => {});
    }, 2500);

    return () => {
      if (cleanupEvents) cleanupEvents();
      window.clearInterval(timer);
    };
  }, []);

  const otherRuns = runningRuns.filter((r) => r.id !== currentRun?.id);

  const handleStartWorkflow = async () => {
    try {
      const run = await api.startWorkflow({
        goal,
        workspaceDir,
        presetId: selectedPresetId,
        dryRun,
        simulateFailover: dryRun && simulateFailover,
      });
      localStorage.setItem(`ws:${selectedPresetId}`, workspaceDir);
      setCurrentRun(run);
      setInspectedTask(null);
      showToast(
        dryRun
          ? "Đã bắt đầu chạy diễn tập luồng phối hợp AI!"
          : "Đã giao việc cho Đội ngũ AI bắt đầu thực thi!"
      );
    } catch (e) {
      showToast(`Lỗi: ${String(e)}`);
    }
  };

  // Mỗi ngày chạy vào các giờ cố định: mỗi giờ là 1 lịch riêng lặp 24h, chạy trong scheduleRuns ngày.
  const handleAddDailyTimes = async () => {
    const times = scheduleTimes.filter((t) => /^\d{2}:\d{2}$/.test(t));
    if (!times.length || new Set(times).size !== times.length) {
      showToast("Nhập đủ giờ cho từng lần chạy, không trùng nhau");
      return;
    }
    const startDay = scheduleAt ? scheduleAt.slice(0, 10) : "";
    try {
      for (const t of times) {
        const first = new Date(`${startDay || new Date().toLocaleDateString("sv")}T${t}`);
        if (first.getTime() <= Date.now()) first.setDate(first.getDate() + 1);
        await api.addSchedule({
          goal,
          workspace_dir: workspaceDir,
          preset_id: selectedPresetId,
          dry_run: dryRun,
          next_run_at: Math.floor(first.getTime() / 1000),
          every_seconds: 86400,
          runs_left: scheduleRuns,
        });
      }
      await refreshAll();
      showToast(`Đã hẹn ${times.length} lần/ngày lúc ${times.join(", ")}. Nhớ để máy bật và phần mềm mở.`);
    } catch (e) {
      showToast(`Lỗi: ${String(e)}`);
    }
  };

  const handleAddSchedule = async () => {
    if (scheduleKind === "times") return handleAddDailyTimes();
    const at = Math.floor(new Date(scheduleAt).getTime() / 1000);
    if (!at) {
      showToast("Chọn ngày giờ chạy lần đầu");
      return;
    }
    const once = scheduleKind === "once";
    try {
      await api.addSchedule({
        goal,
        workspace_dir: workspaceDir,
        preset_id: selectedPresetId,
        dry_run: dryRun,
        next_run_at: at,
        every_seconds: once
          ? 0
          : scheduleEvery * (scheduleKind === "hour" ? 3600 : 86400),
        runs_left: once ? 1 : scheduleRuns,
      });
      await refreshAll();
      showToast("Đã hẹn lịch. Nhớ để máy bật và phần mềm mở tới giờ chạy.");
    } catch (e) {
      showToast(`Lỗi: ${String(e)}`);
    }
  };

  const copyText = async (label: string, value: string) => {
    try {
      await navigator.clipboard.writeText(value);
      showToast(`Đã chép ${label} vào bộ nhớ tạm!`);
    } catch {
      showToast("Không thể truy cập clipboard");
    }
  };

  const handleAddAccount = async () => {
    if (!newLabel.trim()) {
      showToast("Vui lòng đặt tên cho thẻ tài khoản (ví dụ: Suno Pro Gmail 2)");
      return;
    }
    try {
      const acc = await api.addAccount({
        label: newLabel,
        account_hint: newHint || "Hồ sơ cô lập độc lập",
        platform: newPlatform,
        mode: newMode,
        web_url: newUrl || undefined,
        priority: newPriority,
      });
      setNewLabel("");
      setNewHint("");
      setNewUrl("");
      await refreshAll();
      // Thẻ CLI mà máy thiếu lệnh: mở luôn cửa sổ cài + đăng nhập
      const needsInstall =
        acc.mode === "cli" &&
        (await api.detectClis()).some((c) => c.platform === acc.platform && !c.installed);
      showToast(
        needsInstall ? await api.openAccountLogin(acc.id) : "Đã tạo thẻ tài khoản cô lập mới!"
      );
    } catch (e) {
      showToast(`Lỗi: ${String(e)}`);
    }
  };

  const [editing, setEditing] = useState<WorkflowPreset | null>(null);

  const updateStep = (idx: number, patch: Partial<StepTemplate>) =>
    setEditing((p) =>
      p && { ...p, steps: p.steps.map((s, i) => (i === idx ? { ...s, ...patch } : s)) }
    );

  const handleSaveEdit = async () => {
    if (!editing) return;
    if (!editing.name.trim()) {
      showToast("Quy trình cần có tên");
      return;
    }
    try {
      await api.saveCustomPreset(editing);
      setEditing(null);
      await refreshAll();
      showToast("Đã lưu thay đổi quy trình");
    } catch (e) {
      showToast(`Lỗi: ${String(e)}`);
    }
  };

  const handleDeletePresets = async (ids: string[], label: string) => {
    if (!ids.length) return;
    if (!window.confirm(`Xóa ${label}? Lịch hẹn dùng quy trình này cũng bị xóa. Không hoàn tác được.`)) return;
    try {
      for (const id of ids) await api.deletePreset(id);
      setEditing(null);
      await refreshAll();
      showToast(`Đã xóa ${label}`);
    } catch (e) {
      showToast(`Lỗi: ${String(e)}`);
    }
  };

  const accountName = (id?: string | null) =>
    accounts.find((a) => a.id === id)?.label ?? "(tài khoản đã xóa)";

  const handleCreateCustomPreset = async () => {
    if (!customName.trim()) {
      showToast("Vui lòng nhập tên quy trình mới");
      return;
    }
    const steps: StepTemplate[] = [
      {
        step_key: "step_plan",
        title: "Bước 1: Phân Tích & Lập Dàn Ý Chiến Lược",
        role_name: "Trưởng nhóm Kế hoạch",
        preferred_platforms: [step1Platform, "gemini", "chatgpt"],
        depends_on: [],
        prompt_template:
          "Phân tích và lập kế hoạch chi tiết cho mục tiêu: {{GOAL}}. Xuất JSON gồm summary, title_suggestion, style_tags, main_content.",
        target_file: "01-ke-hoach.md",
        expects_download: false,
      },
      {
        step_key: "step_exec",
        title: "Bước 2: Triển Khai Nội Dung / Sản Xuất Chính",
        role_name: "Chuyên viên Thực thi",
        preferred_platforms: [step2Platform, "claude"],
        depends_on: ["step_plan"],
        prompt_template: "Thực thi chi tiết dựa trên kế hoạch cho: {{GOAL}}.",
        target_file:
          step2Platform === "suno" || step2Platform === "muse"
            ? null
            : "02-san-pham.md",
        expects_download: step2Platform === "suno" || step2Platform === "muse",
      },
      {
        step_key: "step_finish",
        title: "Bước 3: Đóng Gói Kết Quả & Nghiệm Thu",
        role_name: "Kỹ sư Hoàn thiện",
        preferred_platforms: [step3Platform, "gemini"],
        depends_on: ["step_exec"],
        prompt_template:
          "Tổng hợp, kiểm duyệt và hoàn thiện đầu ra cuối cùng cho: {{GOAL}}.",
        target_file: "03-ban-hoan-thien.md",
        expects_download: false,
      },
    ];

    const newPreset: WorkflowPreset = {
      id: `custom_${Date.now()}`,
      name: customName.trim(),
      description:
        customDesc.trim() ||
        `Quy trình tùy chỉnh: ${PLATFORM_META[step1Platform].name} -> ${PLATFORM_META[step2Platform].name} -> ${PLATFORM_META[step3Platform].name}`,
      steps,
    };

    try {
      await api.saveCustomPreset(newPreset);
    } catch (e) {
      showToast(`Lỗi: ${String(e)}`);
      return;
    }
    setCustomName("");
    setCustomDesc("");
    await refreshAll();
    setSelectedPresetId(newPreset.id);
    showToast("Đã lưu quy trình đội ngũ AI mới!");
  };

  const waitingWebTasks =
    currentRun?.tasks.filter((t) => t.status === "waiting_web") ?? [];

  const tasksByCol = {
    pending:
      currentRun?.tasks.filter((t) => t.status === "pending") ?? [],
    running:
      currentRun?.tasks.filter((t) => t.status === "running") ?? [],
    waiting_web: waitingWebTasks,
    done:
      currentRun?.tasks.filter(
        (t) => t.status === "done" || t.status === "failed"
      ) ?? [],
  };

  const nowSec = Math.floor(Date.now() / 1000);

  return (
    <div class="app-shell">
      {toast && <div class="toast-banner">{toast}</div>}

      {/* Thanh tiêu đề trên cùng */}
      <header class="topbar">
        <div class="brand">
          <div class="brand-badge">AI</div>
          <div>
            <div class="brand-title">AI Team Hub</div>
            <div class="brand-sub">
              Điều phối Đa Tài Khoản Pro/Free (0đ API • Lõi Rust Siêu Nhẹ)
            </div>
          </div>
        </div>

        <nav class="nav-tabs">
          <button
            class={`tab-btn ${tab === "board" ? "active" : ""}`}
            onClick={() => setTab("board")}
          >
            Bảng Điều Phối & Kanban
          </button>
          <button
            class={`tab-btn ${tab === "accounts" ? "active" : ""}`}
            onClick={() => setTab("accounts")}
          >
            Tủ Hồ Sơ Đa Tài Khoản ({accounts.length})
          </button>
          <button
            class={`tab-btn ${tab === "presets" ? "active" : ""}`}
            onClick={() => setTab("presets")}
          >
            Thiết Kế Quy Trình ({presets.length})
          </button>
        </nav>
      </header>

      {/* Vùng nội dung chính */}
      <main class="main-area">
        {tab === "board" && (
          <>
            {/* Khung nhập đề bài & cấu hình phiên làm việc */}
            <section class="panel">
              <div class="panel-header">
                <h2 class="panel-title">Giao Đề Bài Cho Đội Ngũ AI</h2>
                <div class="row">
                  {SAMPLE_GOALS.map((sample, idx) => (
                    <span
                      key={idx}
                      class="sample-pill"
                      onClick={() => setGoal(sample)}
                    >
                      Mẫu {idx + 1}
                    </span>
                  ))}
                </div>
              </div>

              <div class="form-grid">
                <div class="field full">
                  <label>Mục tiêu / Đề bài cần đội ngũ AI phối hợp thực hiện</label>
                  <input
                    type="text"
                    value={goal}
                    onInput={(e) =>
                      setGoal((e.target as HTMLInputElement).value)
                    }
                    placeholder="Nhập yêu cầu cụ thể..."
                  />
                </div>

                <div class="field">
                  <label>Quy trình phối hợp Đội ngũ AI</label>
                  <select
                    value={selectedPresetId}
                    onChange={(e) =>
                      setSelectedPresetId(
                        (e.target as HTMLSelectElement).value
                      )
                    }
                  >
                    {presets.map((p) => (
                      <option key={p.id} value={p.id}>
                        {p.name}
                      </option>
                    ))}
                  </select>
                </div>

                <div class="field">
                  <label>
                    Thư mục dự án an toàn (AI chỉ được phép đọc/ghi trong thư mục này)
                  </label>
                  <div class="row" style={{ flexWrap: "nowrap" }}>
                    <input
                      type="text"
                      style={{ flex: 1 }}
                      value={workspaceDir}
                      onInput={(e) =>
                        setWorkspaceDir((e.target as HTMLInputElement).value)
                      }
                    />
                    <button
                      class="btn"
                      onClick={async () => {
                        const picked = await api.pickFolder(workspaceDir);
                        if (picked) setWorkspaceDir(picked);
                      }}
                    >
                      Chọn thư mục...
                    </button>
                  </div>
                </div>

                <div
                  class="field full"
                  style={{
                    flexDirection: "row",
                    justifyContent: "space-between",
                    alignItems: "center",
                    marginTop: "4px",
                  }}
                >
                  <div class="row" style={{ gap: "18px" }}>
                    <label
                      style={{
                        display: "flex",
                        alignItems: "center",
                        gap: "7px",
                        color: "#e2e8f0",
                        cursor: "pointer",
                      }}
                    >
                      <input
                        type="checkbox"
                        checked={dryRun}
                        onChange={(e) =>
                          setDryRun((e.target as HTMLInputElement).checked)
                        }
                      />
                      <span>
                        Chế độ Diễn Tập Nhanh (Kiểm tra luồng & xuất file mẫu mà chưa cần đăng nhập)
                      </span>
                    </label>

                    {dryRun && (
                      <label
                        style={{
                          display: "flex",
                          alignItems: "center",
                          gap: "7px",
                          color: "#fcd34d",
                          cursor: "pointer",
                        }}
                      >
                        <input
                          type="checkbox"
                          checked={simulateFailover}
                          onChange={(e) =>
                            setSimulateFailover(
                              (e.target as HTMLInputElement).checked
                            )
                          }
                        />
                        <span>
                          Mô phỏng Nick 1 hết lượt ➔ Tự nhảy sang Nick dự phòng
                        </span>
                      </label>
                    )}
                  </div>

                  <div class="row">
                    {currentRun && currentRun.status === "running" && (
                      <button
                        class="btn btn-danger"
                        onClick={() => api.cancelRun(currentRun.id)}
                      >
                        Dừng phiên chạy
                      </button>
                    )}
                    {(currentRun?.status === "failed" ||
                      currentRun?.status === "cancelled") && (
                      <button
                        class="btn"
                        title="Giữ các bước đã xong, chỉ làm lại từ chỗ lỗi hoặc bị dừng"
                        onClick={() =>
                          api
                            .resumeRun(currentRun.id)
                            .catch((e) => showToast(String(e)))
                        }
                      >
                        ⏯ Chạy tiếp từ bước lỗi
                      </button>
                    )}
                    <button
                      class="btn btn-primary"
                      onClick={handleStartWorkflow}
                    >
                      {dryRun
                        ? "▶ Chạy Diễn Tập Đội Ngũ AI"
                        : "🚀 Giao Việc Thực Tế Ngay"}
                    </button>
                  </div>
                </div>
              </div>
            </section>

            {otherRuns.length > 0 && (
              <section class="panel">
                <div class="panel-header">
                  <h2 class="panel-title">Phiên khác đang chạy ({otherRuns.length})</h2>
                </div>
                {otherRuns.map((r) => (
                  <div class="row" key={r.id} style={{ justifyContent: "space-between" }}>
                    <span>
                      <b>{r.preset_name}</b> · bắt đầu {r.created_at} · đang ở:{" "}
                      {r.tasks.find((t) => t.status === "running" || t.status === "waiting_web")
                        ?.title ?? "chờ tới lượt"}
                    </span>
                    <button
                      class="btn btn-danger"
                      onClick={() =>
                        api
                          .cancelRun(r.id)
                          .then(() => showToast("Đã dừng phiên"))
                          .catch((e) => showToast(String(e)))
                      }
                    >
                      Dừng phiên này
                    </button>
                  </div>
                ))}
              </section>
            )}

            <section class="panel">
              <div class="panel-header">
                <h2 class="panel-title">⏰ Hẹn Lịch Chạy</h2>
                <span style={{ fontSize: "12.5px", color: "#94a3b8" }}>
                  Dùng đề bài, quy trình, thư mục ở khung trên. Máy phải bật và
                  phần mềm đang mở.
                </span>
              </div>

              <div class="row">
                <select
                  value={scheduleKind}
                  onChange={(e) =>
                    setScheduleKind(
                      (e.target as HTMLSelectElement).value as
                        | "once"
                        | "hour"
                        | "day"
                        | "times"
                    )
                  }
                >
                  <option value="once">Đặt trước ngày giờ (1 lần)</option>
                  <option value="hour">Định kỳ theo giờ</option>
                  <option value="day">Định kỳ theo ngày</option>
                  <option value="times">Mỗi ngày vào các giờ cố định</option>
                </select>
                {scheduleKind === "times" ? (
                  <>
                    <span>Từ ngày</span>
                    <input
                      type="date"
                      value={scheduleAt.slice(0, 10)}
                      onInput={(e) =>
                        setScheduleAt(`${(e.target as HTMLInputElement).value}T00:00`)
                      }
                    />
                    <span>, mỗi ngày</span>
                    <input
                      type="number"
                      min={1}
                      max={12}
                      style={{ width: "64px" }}
                      aria-label="Số lần chạy mỗi ngày"
                      value={scheduleTimes.length}
                      onInput={(e) => {
                        const n = Math.min(12, Math.max(1, Number((e.target as HTMLInputElement).value) || 1));
                        setScheduleTimes((prev) =>
                          Array.from({ length: n }, (_, i) => prev[i] ?? prev[prev.length - 1] ?? "09:00")
                        );
                      }}
                    />
                    <span>lần, lúc</span>
                    {scheduleTimes.map((t, i) => (
                      <input
                        key={i}
                        type="time"
                        aria-label={`Giờ chạy lần ${i + 1}`}
                        value={t}
                        onInput={(e) => {
                          const v = (e.target as HTMLInputElement).value;
                          setScheduleTimes((prev) => prev.map((x, j) => (j === i ? v : x)));
                        }}
                      />
                    ))}
                    <span>, trong</span>
                    <input
                      type="number"
                      min={1}
                      max={1000}
                      style={{ width: "76px" }}
                      aria-label="Số ngày"
                      value={scheduleRuns}
                      onInput={(e) =>
                        setScheduleRuns(Number((e.target as HTMLInputElement).value) || 1)
                      }
                    />
                    <span>ngày</span>
                  </>
                ) : (
                  <>
                    <span>Bắt đầu</span>
                    <input
                      type="datetime-local"
                      value={scheduleAt}
                      onInput={(e) =>
                        setScheduleAt((e.target as HTMLInputElement).value)
                      }
                    />
                  </>
                )}
                {(scheduleKind === "hour" || scheduleKind === "day") && (
                  <>
                    <span>mỗi</span>
                    <input
                      type="number"
                      min={1}
                      style={{ width: "76px" }}
                      value={scheduleEvery}
                      onInput={(e) =>
                        setScheduleEvery(
                          Number((e.target as HTMLInputElement).value) || 1
                        )
                      }
                    />
                    <span>{scheduleKind === "hour" ? "giờ" : "ngày"}, chạy</span>
                    <input
                      type="number"
                      min={1}
                      max={1000}
                      style={{ width: "84px" }}
                      value={scheduleRuns}
                      onInput={(e) =>
                        setScheduleRuns(
                          Number((e.target as HTMLInputElement).value) || 1
                        )
                      }
                    />
                    <span>lần</span>
                  </>
                )}
                <button class="btn btn-primary" onClick={handleAddSchedule}>
                  {dryRun ? "Hẹn lịch (diễn tập)" : "Hẹn lịch chạy thật"}
                </button>
              </div>

              {schedules.map((s) => (
                <div
                  key={s.id}
                  class="row"
                  style={{
                    justifyContent: "space-between",
                    flexWrap: "nowrap",
                    marginTop: "8px",
                    fontSize: "13px",
                  }}
                >
                  <span>
                    <b>
                      {s.runs_left > 0
                        ? `${new Date(s.next_run_at * 1000).toLocaleString("vi-VN")} · còn ${s.runs_left} lần`
                        : "Đã chạy hết"}
                    </b>
                    {" · "}
                    {presets.find((p) => p.id === s.preset_id)?.name}
                    {" · "}
                    {s.goal}
                    {s.dry_run ? " · diễn tập" : ""}
                    {s.last_note ? ` — ${s.last_note}` : ""}
                  </span>
                  <button
                    class="btn btn-sm btn-danger"
                    onClick={async () => {
                      await api.deleteSchedule(s.id!);
                      await refreshAll();
                    }}
                  >
                    Xoá
                  </button>
                </div>
              ))}
            </section>

            {/* Thanh Bàn Giao Nhanh 1 Chạm khi có Ngăn Web (Suno / Muse / DeepSeek / Web) đang mở */}
            {(currentRun?.status === "running" ? waitingWebTasks : []).map((wTask) => (
              <section key={wTask.id} class="web-bridge-box">
                <div
                  style={{
                    display: "flex",
                    justifyContent: "space-between",
                    alignItems: "center",
                    flexWrap: "wrap",
                    gap: "8px",
                  }}
                >
                  <div>
                    <strong style={{ color: "#fcd34d", fontSize: "14.5px" }}>
                      🌐 Ngăn Web Cô Lập đang thức: {wTask.assigned_account_label}
                    </strong>
                    <div style={{ fontSize: "12.5px", color: "#cbd5e1" }}>
                      Bước công việc: <b>{wTask.title}</b> —{" "}
                      {wTask.expects_download
                        ? "Hệ thống đang tự động canh thư mục Downloads: ngay khi bạn bấm tải file nhạc (.mp3/.wav) về, phần mềm sẽ tự thu gom vào dự án và đưa Web về ngủ đông!"
                        : "Dùng các nút Dán nhanh 1 chạm bên dưới để chuyển dữ liệu vào Ngăn Web an toàn."}
                    </div>
                  </div>

                  <div class="row">
                    {wTask.assigned_account_id && (
                      <button
                        class="btn btn-sm"
                        onClick={() =>
                          api.wakeWebAccount(wTask.assigned_account_id!)
                        }
                      >
                        Hiện lại cửa sổ Web
                      </button>
                    )}
                    <button
                      class="btn btn-sm btn-amber"
                      onClick={() =>
                        api.switchExhaustedWebAccount(wTask.run_id, wTask.id)
                      }
                    >
                      ⚡ Nick này hết lượt ➔ Chuyển Nick dự phòng
                    </button>
                  </div>
                </div>

                {/* Các nút Copy 1 chạm chuẩn cho Suno / Muse / Web Chat */}
                <div class="row">
                  {wTask.handoff?.title_suggestion && (
                    <button
                      class="btn btn-sm"
                      onClick={() =>
                        copyText(
                          "Tiêu đề bài",
                          wTask.handoff!.title_suggestion
                        )
                      }
                    >
                      📋 Copy Tiêu đề ({wTask.handoff.title_suggestion.slice(0, 26)})
                    </button>
                  )}
                  {wTask.handoff?.style_tags && (
                    <button
                      class="btn btn-sm"
                      onClick={() =>
                        copyText("Thẻ Style Nhạc", wTask.handoff!.style_tags)
                      }
                    >
                      🎵 Copy Style of Music
                    </button>
                  )}
                  {wTask.handoff?.main_content && (
                    <button
                      class="btn btn-sm"
                      onClick={() =>
                        copyText(
                          "Lời bài hát / Nội dung",
                          wTask.handoff!.main_content
                        )
                      }
                    >
                      📝 Copy Lời / Nội dung bàn giao
                    </button>
                  )}
                  <button
                    class="btn btn-sm"
                    onClick={() =>
                      copyText("Toàn bộ Prompt", wTask.prompt_payload)
                    }
                  >
                    📄 Copy Toàn bộ Prompt bước này
                  </button>
                  {!wTask.expects_download && (
                    <>
                      <button
                        class="btn btn-sm"
                        onClick={() =>
                          api
                            .shareHandoffFile(wTask.run_id, wTask.id, "copy")
                            .then(() =>
                              showToast(
                                "Đã chép file bàn giao. Bấm vào ô chat rồi nhấn Ctrl+V để đính kèm."
                              )
                            )
                            .catch((e) => showToast(String(e)))
                        }
                      >
                        📎 Chép file bàn giao
                      </button>
                      <button
                        class="btn btn-sm"
                        onClick={() =>
                          api
                            .shareHandoffFile(wTask.run_id, wTask.id, "show")
                            .catch((e) => showToast(String(e)))
                        }
                      >
                        📂 Mở thư mục chứa file
                      </button>
                    </>
                  )}
                </div>

                {wTask.handoff?.main_content && (
                  <div class="code-preview">{wTask.handoff.main_content}</div>
                )}

                <div class="row" style={{ marginTop: "4px" }}>
                  <textarea
                    rows={4}
                    style={{ flex: 1 }}
                    placeholder={
                      wTask.collect_downloads
                        ? `Đã gom ${wTask.output_files.length} file. Tải đủ các cảnh rồi bấm Hoàn tất (ghi chú tùy chọn)...`
                        : wTask.expects_download
                        ? "(Tùy chọn) Ghi chú trước khi chuyển sang bước kế tiếp..."
                        : "Bắt buộc: dán kết quả văn bản từ Web vào đây..."
                    }
                    value={webNotes[wTask.id] ?? ""}
                    onInput={(e) => {
                      const value = (e.target as HTMLTextAreaElement).value;
                      setWebNotes((prev) => ({ ...prev, [wTask.id]: value }));
                    }}
                  />
                  <button
                    class="btn btn-primary"
                    onClick={async () => {
                      try {
                        await api.completeWebStep(
                          wTask.run_id,
                          wTask.id,
                          webNotes[wTask.id] || null,
                          true
                        );
                        setWebNotes((prev) => ({ ...prev, [wTask.id]: "" }));
                        showToast(
                          "Đã hoàn tất bước Web & đưa cửa sổ về Ngủ Đông giải phóng RAM!"
                        );
                      } catch (e) {
                        showToast(String(e));
                      }
                    }}
                  >
                    ✅ Hoàn tất bước này & Ngủ đông Web
                  </button>
                </div>
              </section>
            ))}

            {/* Bảng Kanban 4 Cột */}
            <section class="kanban-grid">
              <div class="kanban-col">
                <div class="kanban-col-head">
                  <span>⏳ 1. Chờ tới lượt</span>
                  <span class="chip">{tasksByCol.pending.length}</span>
                </div>
                {tasksByCol.pending.map((t) => (
                  <TaskCardView
                    key={t.id}
                    task={t}
                    onInspect={setInspectedTask}
                  />
                ))}
              </div>

              <div class="kanban-col">
                <div class="kanban-col-head">
                  <span style={{ color: "#38bdf8" }}>
                    ⚙️ 2. Đang chạy ngầm (CLI)
                  </span>
                  <span class="chip">{tasksByCol.running.length}</span>
                </div>
                {tasksByCol.running.map((t) => (
                  <TaskCardView
                    key={t.id}
                    task={t}
                    onInspect={setInspectedTask}
                  />
                ))}
              </div>

              <div class="kanban-col">
                <div class="kanban-col-head">
                  <span style={{ color: "#fcd34d" }}>
                    🌐 3. Ngăn Web (Suno/Muse/Web)
                  </span>
                  <span class="chip">{tasksByCol.waiting_web.length}</span>
                </div>
                {tasksByCol.waiting_web.map((t) => (
                  <TaskCardView
                    key={t.id}
                    task={t}
                    onInspect={setInspectedTask}
                  />
                ))}
              </div>

              <div class="kanban-col">
                <div class="kanban-col-head">
                  <span style={{ color: "#34d399" }}>
                    ✅ 4. Đã hoàn thành / Xuất file
                  </span>
                  <span class="chip">{tasksByCol.done.length}</span>
                </div>
                {tasksByCol.done.map((t) => (
                  <TaskCardView
                    key={t.id}
                    task={t}
                    onInspect={setInspectedTask}
                  />
                ))}
              </div>
            </section>

            {/* Khung xem chi tiết dữ liệu bàn giao của thẻ được bấm */}
            {inspectedTask && (
              <section class="panel">
                <div class="panel-header">
                  <h3 class="panel-title">
                    Chi tiết bàn giao: {inspectedTask.title} (
                    {inspectedTask.assigned_account_label || "Chưa gán"})
                  </h3>
                  <button
                    class="btn btn-sm"
                    onClick={() => setInspectedTask(null)}
                  >
                    Đóng
                  </button>
                </div>
                {inspectedTask.output_files.length > 0 && (
                  <div
                    style={{
                      fontSize: "12.5px",
                      color: "#34d399",
                      marginBottom: "8px",
                    }}
                  >
                    📁 File đã lưu an toàn:{" "}
                    {inspectedTask.output_files.join(" , ")}
                  </div>
                )}
                <div class="code-preview" style={{ maxHeight: "240px" }}>
                  {inspectedTask.handoff?.main_content ||
                    inspectedTask.error_note ||
                    inspectedTask.prompt_payload}
                </div>
              </section>
            )}

            {/* Nhật ký tự động chuyển đổi tài khoản / model */}
            <section class="panel">
              <div class="panel-header">
                <h3 class="panel-title">
                  ⚡ Nhật Ký Tự Động Chuyển Đổi Tài Khoản & Dự Phòng (
                  {failovers.length})
                </h3>
              </div>
              {failovers.length === 0 ? (
                <div style={{ color: "var(--text-muted)", fontSize: "13px" }}>
                  Chưa phát sinh sự kiện hết hạn mức nào. Khi một tài khoản báo hết lượt (ví dụ giới hạn 5 giờ), hệ thống sẽ tự động nhảy sang tài khoản dự phòng và ghi nhật ký tại đây.
                </div>
              ) : (
                <div
                  style={{
                    display: "flex",
                    flexDirection: "column",
                    gap: "7px",
                  }}
                >
                  {failovers.slice(0, 8).map((ev) => (
                    <div key={ev.id} class="failover-item">
                      <span class="chip">{ev.created_at}</span>
                      <strong>{ev.task_title}:</strong>
                      <span style={{ color: "#fca5a5" }}>
                        {ev.from_account}
                      </span>
                      <span>➔</span>
                      <span style={{ color: "#34d399", fontWeight: 700 }}>
                        {ev.to_account}
                      </span>
                      <span style={{ color: "var(--text-muted)" }}>
                        ({ev.reason})
                      </span>
                    </div>
                  ))}
                </div>
              )}
            </section>
          </>
        )}

        {tab === "accounts" && (
          <>
            {/* Trạng thái CLI trên máy */}
            <section class="panel">
              <div class="panel-header">
                <h2 class="panel-title">
                  Trạng Thái Công Cụ Chạy Ngầm (CLI) Trên Máy Tính Này
                </h2>
                <button
                  class="btn btn-sm"
                  onClick={() => api.detectClis().then(setClis)}
                >
                  Quét lại máy
                </button>
              </div>
              <div class="row" style={{ gap: "12px" }}>
                {clis.map((c) => (
                  <div
                    key={c.command}
                    class="chip"
                    style={{
                      padding: "6px 12px",
                      border: `1px solid ${
                        c.installed ? "#10b981" : "#475569"
                      }`,
                    }}
                  >
                    <span
                      style={{
                        color: c.installed ? "#34d399" : "#94a3b8",
                        fontWeight: 700,
                      }}
                    >
                      {PLATFORM_META[c.platform].name} (`{c.command}`):
                    </span>
                    <span>
                      {c.installed
                        ? "Đã cài sẵn (Chạy ngầm siêu nhẹ)"
                        : "Chưa cài CLI (Có thể chuyển thẻ sang Ngăn Web Cô Lập)"}
                    </span>
                  </div>
                ))}
              </div>
            </section>

            {/* Form thêm thẻ tài khoản Pro / Free mới */}
            <section class="panel">
              <div class="panel-header">
                <h2 class="panel-title">
                  + Thêm Thẻ Tài Khoản Mới (Mỗi Thẻ Có Hồ Sơ & Cookie Độc Lập 100%)
                </h2>
              </div>
              <div class="form-grid">
                <div class="field">
                  <label>Nền tảng AI (7 công cụ hỗ trợ)</label>
                  <select
                    value={newPlatform}
                    onChange={(e) => {
                      const p = (e.target as HTMLSelectElement)
                        .value as PlatformKind;
                      setNewPlatform(p);
                      setNewMode(
                        PLATFORM_META[p].supportsCli ? "cli" : "web_isolated"
                      );
                    }}
                  >
                    {(Object.keys(PLATFORM_META) as PlatformKind[]).map((k) => (
                      <option key={k} value={k}>
                        {PLATFORM_META[k].name}
                      </option>
                    ))}
                  </select>
                </div>

                <div class="field">
                  <label>Hình thức kết nối</label>
                  <select
                    value={newMode}
                    onChange={(e) =>
                      setNewMode(
                        (e.target as HTMLSelectElement).value as ConnectionMode
                      )
                    }
                  >
                    <option value="cli">
                      Chạy ngầm qua CLI chính hãng (Tốn ~0MB RAM Web)
                    </option>
                    <option value="web_isolated">
                      Ngăn Web Cô Lập Cookie + Tự động Ngủ đông
                    </option>
                  </select>
                </div>

                <div class="field">
                  <label>Tên gợi nhớ (Ví dụ: Suno Pro - Gmail Nhạc 2)</label>
                  <input
                    type="text"
                    value={newLabel}
                    onInput={(e) =>
                      setNewLabel((e.target as HTMLInputElement).value)
                    }
                    placeholder="Nhập tên phân biệt tài khoản..."
                  />
                </div>

                <div class="field">
                  <label>Ghi chú Email / Loại gói Pro và Thứ tự ưu tiên</label>
                  <div class="row" style={{ flexWrap: "nowrap" }}>
                    <input
                      type="text"
                      style={{ flex: 1 }}
                      value={newHint}
                      onInput={(e) =>
                        setNewHint((e.target as HTMLInputElement).value)
                      }
                      placeholder="VD: gmail2@gmail.com (Gói Pro)"
                    />
                    <input
                      type="number"
                      min={1}
                      max={10}
                      style={{ width: "84px" }}
                      value={newPriority}
                      onInput={(e) =>
                        setNewPriority(
                          Number((e.target as HTMLInputElement).value) || 1
                        )
                      }
                      title="Độ ưu tiên (1 là ưu tiên gọi đầu tiên)"
                    />
                    <button class="btn btn-primary" onClick={handleAddAccount}>
                      + Thêm Thẻ
                    </button>
                  </div>
                </div>
              </div>
            </section>

            {/* Danh sách các thẻ tài khoản */}
            <section class="accounts-grid">
              {accounts.map((acc) => {
                const meta = PLATFORM_META[acc.platform];
                const inCooldown =
                  acc.cooldown_until !== null && acc.cooldown_until > nowSec;
                const remainMin = inCooldown
                  ? Math.max(1, Math.ceil((acc.cooldown_until! - nowSec) / 60))
                  : 0;

                return (
                  <div
                    key={acc.id}
                    class={`account-card ${acc.enabled ? "" : "disabled"}`}
                  >
                    <div
                      style={{
                        display: "flex",
                        justifyContent: "space-between",
                        alignItems: "center",
                      }}
                    >
                      <span
                        class="chip"
                        style={{
                          background: `${meta.color}22`,
                          color: meta.color,
                          border: `1px solid ${meta.color}55`,
                        }}
                      >
                        {meta.name} • Ưu tiên #{acc.priority}
                      </span>
                      <span class="chip">
                        {acc.mode === "cli"
                          ? "⚙️ CLI Chạy Ngầm"
                          : "🌐 Ngăn Web Cô Lập"}
                      </span>
                    </div>

                    <div>
                      <div style={{ fontWeight: 700, fontSize: "14px" }}>
                        {acc.label}
                      </div>
                      <div class="task-meta">{acc.account_hint}</div>
                    </div>

                    {inCooldown ? (
                      <div
                        style={{
                          fontSize: "12px",
                          color: "#fcd34d",
                          background: "rgba(245,158,11,0.12)",
                          padding: "6px 9px",
                          borderRadius: "7px",
                        }}
                      >
                        ⏳ Đang tạm nghỉ hồi lượt ({remainMin} phút) —{" "}
                        {acc.last_error}
                      </div>
                    ) : (
                      <div style={{ fontSize: "12px", color: "#34d399" }}>
                        ● Sẵn sàng nhận việc (Hồ sơ Cookie tách biệt)
                      </div>
                    )}

                    <div class="row" style={{ marginTop: "auto" }}>
                      <button
                        class="btn btn-sm btn-primary"
                        onClick={async () => {
                          try {
                            const msg = await api.openAccountLogin(acc.id);
                            showToast(msg);
                          } catch (e) {
                            showToast(String(e));
                          }
                        }}
                      >
                        🔑 Mở đăng nhập riêng
                      </button>

                      <button
                        class="btn btn-sm"
                        onClick={async () => {
                          const nextMode: ConnectionMode =
                            acc.mode === "cli" ? "web_isolated" : "cli";
                          await api.toggleAccountMode(acc.id, nextMode);
                          await refreshAll();
                          showToast(
                            `Đã đổi sang chế độ ${
                              nextMode === "cli"
                                ? "CLI Chạy Ngầm"
                                : "Ngăn Web Cô Lập"
                            }`
                          );
                        }}
                      >
                        Đổi {acc.mode === "cli" ? "sang Web" : "sang CLI"}
                      </button>

                      {inCooldown && (
                        <button
                          class="btn btn-sm btn-amber"
                          onClick={async () => {
                            await api.clearCooldown(acc.id);
                            await refreshAll();
                          }}
                        >
                          Mở khóa ngay
                        </button>
                      )}

                      <button
                        class="btn btn-sm"
                        onClick={async () => {
                          await api.toggleAccountEnabled(acc.id, !acc.enabled);
                          await refreshAll();
                        }}
                      >
                        {acc.enabled ? "Tạm tắt" : "Bật lại"}
                      </button>

                      <button
                        class="btn btn-sm btn-danger"
                        onClick={async () => {
                          if (!window.confirm(`Xóa thẻ tài khoản "${acc.label}"?`)) return;
                          await api.deleteAccount(acc.id);
                          await refreshAll();
                        }}
                      >
                        Xóa
                      </button>
                    </div>
                  </div>
                );
              })}
            </section>
          </>
        )}

        {tab === "presets" && (
          <>
            <section class="panel">
              <div class="panel-header">
                <h2 class="panel-title">
                  + Tự Lắp Ghép Quy Trình Phối Hợp Đội Ngũ AI Mới
                </h2>
                {presets.length > 0 && (
                  <button
                    class="btn btn-sm btn-danger"
                    onClick={() =>
                      handleDeletePresets(
                        presets.map((p) => p.id),
                        `tất cả ${presets.length} quy trình`
                      )
                    }
                  >
                    🗑 Xóa hết quy trình
                  </button>
                )}
              </div>
              <div class="form-grid">
                <div class="field">
                  <label>Tên quy trình đội ngũ</label>
                  <input
                    type="text"
                    value={customName}
                    onInput={(e) =>
                      setCustomName((e.target as HTMLInputElement).value)
                    }
                    placeholder="VD: Đội Sáng tác Nhạc Quảng Cáo & Landing Page"
                  />
                </div>
                <div class="field">
                  <label>Mô tả ngắn</label>
                  <input
                    type="text"
                    value={customDesc}
                    onInput={(e) =>
                      setCustomDesc((e.target as HTMLInputElement).value)
                    }
                    placeholder="Mô tả mục đích quy trình..."
                  />
                </div>

                <div class="field full">
                  <label>Chọn AI Chủ Lực cho 3 Chặng Phối Hợp (Tự động có dự phòng khi hết lượt)</label>
                  <div class="row">
                    <span>Chặng 1 (Lập kế hoạch):</span>
                    <select
                      value={step1Platform}
                      onChange={(e) =>
                        setStep1Platform(
                          (e.target as HTMLSelectElement).value as PlatformKind
                        )
                      }
                    >
                      {(Object.keys(PLATFORM_META) as PlatformKind[]).map(
                        (k) => (
                          <option key={k} value={k}>
                            {PLATFORM_META[k].name}
                          </option>
                        )
                      )}
                    </select>

                    <span>➔ Chặng 2 (Sản xuất / Tạo nhạc / Code):</span>
                    <select
                      value={step2Platform}
                      onChange={(e) =>
                        setStep2Platform(
                          (e.target as HTMLSelectElement).value as PlatformKind
                        )
                      }
                    >
                      {(Object.keys(PLATFORM_META) as PlatformKind[]).map(
                        (k) => (
                          <option key={k} value={k}>
                            {PLATFORM_META[k].name}
                          </option>
                        )
                      )}
                    </select>

                    <span>➔ Chặng 3 (Hoàn thiện / Nghiệm thu):</span>
                    <select
                      value={step3Platform}
                      onChange={(e) =>
                        setStep3Platform(
                          (e.target as HTMLSelectElement).value as PlatformKind
                        )
                      }
                    >
                      {(Object.keys(PLATFORM_META) as PlatformKind[]).map(
                        (k) => (
                          <option key={k} value={k}>
                            {PLATFORM_META[k].name}
                          </option>
                        )
                      )}
                    </select>

                    <button
                      class="btn btn-primary"
                      onClick={handleCreateCustomPreset}
                    >
                      Lưu Quy Trình Mới
                    </button>
                  </div>
                </div>
              </div>
            </section>

            {presets.map((p) =>
              editing?.id === p.id ? (
              <section key={p.id} class="panel">
                <div class="panel-header">
                  <h3 class="panel-title">✏️ Sửa quy trình</h3>
                  <div class="row">
                    <button class="btn btn-sm" onClick={() => setEditing(null)}>
                      Hủy
                    </button>
                    <button class="btn btn-sm btn-primary" onClick={handleSaveEdit}>
                      Lưu thay đổi
                    </button>
                  </div>
                </div>
                <div class="form-grid">
                  <div class="field">
                    <label>Tên quy trình</label>
                    <input
                      type="text"
                      value={editing.name}
                      onInput={(e) => {
                        const name = (e.target as HTMLInputElement).value;
                        setEditing((x) => x && { ...x, name });
                      }}
                    />
                  </div>
                  <div class="field">
                    <label>Mô tả ngắn</label>
                    <input
                      type="text"
                      value={editing.description}
                      onInput={(e) => {
                        const description = (e.target as HTMLInputElement).value;
                        setEditing((x) => x && { ...x, description });
                      }}
                    />
                  </div>
                </div>
                {editing.steps.map((s, idx) => {
                  const mainPlatform = s.preferred_platforms[0];
                  return (
                    <div key={s.step_key} class="task-card" style={{ marginTop: "10px" }}>
                      <div class="form-grid">
                        <div class="field">
                          <label>Bước {idx + 1}: tên bước</label>
                          <input
                            type="text"
                            value={s.title}
                            onInput={(e) =>
                              updateStep(idx, { title: (e.target as HTMLInputElement).value })
                            }
                          />
                        </div>
                        <div class="field">
                          <label>AI chính</label>
                          <select
                            value={mainPlatform}
                            onChange={(e) => {
                              const pl = (e.target as HTMLSelectElement).value as PlatformKind;
                              updateStep(idx, {
                                preferred_platforms: [pl, ...s.preferred_platforms.filter((x) => x !== pl)],
                                main_account_id: null,
                              });
                            }}
                          >
                            {(Object.keys(PLATFORM_META) as PlatformKind[]).map((k) => (
                              <option key={k} value={k}>
                                {PLATFORM_META[k].name}
                              </option>
                            ))}
                          </select>
                        </div>
                        <div class="field">
                          <label>Tài khoản chính</label>
                          <select
                            value={s.main_account_id ?? ""}
                            onChange={(e) =>
                              updateStep(idx, {
                                main_account_id: (e.target as HTMLSelectElement).value || null,
                              })
                            }
                          >
                            <option value="">Tự chọn theo thứ tự ưu tiên</option>
                            {accounts
                              .filter((a) => a.platform === mainPlatform)
                              .map((a) => (
                                <option key={a.id} value={a.id}>
                                  {a.label} ({a.mode === "cli" ? "CLI" : "Web"}
                                  {a.enabled ? "" : ", đang tắt"})
                                </option>
                              ))}
                          </select>
                        </div>
                        {!s.expects_download && (
                          <div class="field">
                            <label>File kết quả</label>
                            <input
                              type="text"
                              value={s.target_file ?? ""}
                              onInput={(e) =>
                                updateStep(idx, {
                                  target_file: (e.target as HTMLInputElement).value.trim() || null,
                                })
                              }
                            />
                          </div>
                        )}
                        <div class="field full">
                          <label>Việc giao cho AI ({"{{GOAL}}"} = đề bài)</label>
                          <textarea
                            rows={3}
                            value={s.prompt_template}
                            onInput={(e) =>
                              updateStep(idx, {
                                prompt_template: (e.target as HTMLTextAreaElement).value,
                              })
                            }
                          />
                        </div>
                      </div>
                      <div class="row">
                        <label class="row">
                          <input
                            type="checkbox"
                            checked={Boolean(s.allow_commands)}
                            onChange={(e) =>
                              updateStep(idx, {
                                allow_commands: (e.target as HTMLInputElement).checked,
                              })
                            }
                          />
                          <span>Cho AI tự chạy lệnh trong thư mục dự án (dựng video...), chờ tối đa 30 phút</span>
                        </label>
                        {s.expects_download && (
                          <label class="row">
                            <input
                              type="checkbox"
                              checked={Boolean(s.collect_downloads)}
                              onChange={(e) =>
                                updateStep(idx, {
                                  collect_downloads: (e.target as HTMLInputElement).checked,
                                })
                              }
                            />
                            <span>Gom nhiều file tải về, xong khi bấm Hoàn tất</span>
                          </label>
                        )}
                      </div>
                      <div class="task-meta">
                        Dự phòng khi hết lượt:{" "}
                        {s.preferred_platforms
                          .slice(1)
                          .map((pl) => PLATFORM_META[pl].name)
                          .join(" → ") || "các tài khoản còn lại"}
                      </div>
                    </div>
                  );
                })}
              </section>
              ) : (
              <section key={p.id} class="panel">
                <div class="panel-header">
                  <div>
                    <h3 class="panel-title">{p.name}</h3>
                    <div class="task-meta">{p.description}</div>
                  </div>
                  <div class="row">
                    <button
                      class="btn btn-sm"
                      onClick={() => setEditing(structuredClone(p))}
                    >
                      ✏️ Sửa
                    </button>
                    <button
                      class="btn btn-sm btn-danger"
                      onClick={() => handleDeletePresets([p.id], `quy trình "${p.name}"`)}
                    >
                      🗑 Xóa
                    </button>
                    <button
                      class="btn btn-sm btn-primary"
                      onClick={() => {
                        setSelectedPresetId(p.id);
                        setTab("board");
                      }}
                    >
                      Dùng quy trình này
                    </button>
                  </div>
                </div>
                <div class="row" style={{ gap: "10px" }}>
                  {p.steps.map((s, idx) => (
                    <div
                      key={s.step_key}
                      class="task-card"
                      style={{ flex: "1 1 220px" }}
                    >
                      <div class="task-title">
                        {idx + 1}. {s.title}
                      </div>
                      <div class="task-meta">Vai trò: {s.role_name}</div>
                      <div class="row">
                        {s.preferred_platforms.map((pl, i) => (
                          <span key={pl} class="chip">
                            {i === 0 ? "Chính: " : `Dự phòng ${i}: `}
                            {PLATFORM_META[pl].name}
                          </span>
                        ))}
                        {s.main_account_id && (
                          <span class="chip">Tài khoản: {accountName(s.main_account_id)}</span>
                        )}
                        {s.allow_commands && <span class="chip">Tự chạy lệnh</span>}
                        {s.collect_downloads && <span class="chip">Gom nhiều file</span>}
                      </div>
                    </div>
                  ))}
                </div>
              </section>
              )
            )}
          </>
        )}
      </main>

      {/* Thanh Giám Sát Tài Nguyên Siêu Nhẹ Dưới Đáy */}
      <footer class="status-footer">
        <div class="row" style={{ gap: "18px" }}>
          <span>
            <span class="metric-dot" />
            RAM Lõi Điều Phối:{" "}
            <strong style={{ color: "#34d399" }}>
              {resources ? `${resources.app_ram_mb} MB` : "..."}
            </strong>
          </span>
          <span>
            Luồng CLI chạy ngầm:{" "}
            <strong style={{ color: "#e2e8f0" }}>
              {resources
                ? `${resources.active_cli_workers} / ${resources.max_parallel_workers}`
                : "0"}
            </strong>
          </span>
          <span>
            Ngăn Web đang thức:{" "}
            <strong
              style={{
                color:
                  resources && resources.awake_webviews > 0
                    ? "#fcd34d"
                    : "#94a3b8",
              }}
            >
              {resources ? resources.awake_webviews : 0}
            </strong>
          </span>
          <span>
            Tổng lần tự chuyển tài khoản:{" "}
            <strong style={{ color: "#38bdf8" }}>
              {resources ? resources.total_failovers : 0}
            </strong>
          </span>
        </div>

        <div class="row">
          <button
            class="btn btn-sm"
            onClick={async () => {
              const count = await api.hibernateAllWeb();
              await refreshAll();
              showToast(
                count > 0
                  ? `Đã đưa ${count} Ngăn Web về Ngủ Đông & giải phóng sạch RAM!`
                  : "Tất cả Ngăn Web đều đang ở chế độ Ngủ Đông (0 MB RAM)."
              );
            }}
          >
            ❄️ Ngủ đông toàn bộ Web ngay (Giải phóng RAM)
          </button>
        </div>
      </footer>
    </div>
  );
}

function TaskCardView({
  task,
  onInspect,
}: {
  task: TaskNode;
  onInspect: (t: TaskNode) => void;
}) {
  const cls =
    task.status === "waiting_web"
      ? "waiting-web"
      : task.status === "running"
      ? "running"
      : task.status === "done"
      ? "done"
      : "";

  return (
    <div class={`task-card ${cls}`}>
      <div class="task-title">{task.title}</div>
      <div class="task-meta">Vai trò: {task.role_name}</div>
      <div class="row">
        {task.preferred_platforms.map((p) => (
          <span
            key={p}
            class="chip"
            style={{ color: PLATFORM_META[p].color }}
          >
            {PLATFORM_META[p].name}
          </span>
        ))}
      </div>
      {task.assigned_account_label && (
        <div style={{ fontSize: "12px", color: "#e2e8f0" }}>
          👤 {task.assigned_account_label}
        </div>
      )}
      {task.handoff?.summary && (
        <div
          style={{
            fontSize: "12px",
            color: "#94a3b8",
            background: "rgba(0,0,0,0.22)",
            padding: "6px 8px",
            borderRadius: "6px",
          }}
        >
          {task.handoff.summary}
        </div>
      )}
      {task.error_note && (
        <div style={{ fontSize: "12px", color: "#fca5a5" }}>
          ⚠️ {task.error_note}
        </div>
      )}
      <div
        style={{
          display: "flex",
          justifyContent: "space-between",
          alignItems: "center",
          marginTop: "2px",
        }}
      >
        <span class="task-meta">{task.updated_at}</span>
        <button class="btn btn-sm" onClick={() => onInspect(task)}>
          Xem chi tiết
        </button>
      </div>
    </div>
  );
}
