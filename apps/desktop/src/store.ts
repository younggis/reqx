import { create } from "zustand";
import { api } from "./lib/ipc";
import {
  emptyRequest,
  type BenchConfig,
  type BenchDiff,
  type BenchReport,
  type CapturedExchange,
  type CaptureFilter,
  type Collection,
  type EnvironmentFile,
  type ProxyStatus,
  type ReportListItem,
  type RequestIR,
  type ResponseSnapshot,
  type RunConfig,
  type RunSummary,
  type TestItemResult,
  type TimeBucket,
  type WorkspaceSnapshot,
} from "./types";

export type ModuleKey = "debugger" | "runner" | "bench" | "proxy" | "netdiag" | "settings";

export interface Tab {
  id: string;
  module: ModuleKey;
  title: string;
  request?: RequestIR;
}

export interface Toast {
  id: string;
  text: string;
  kind: "ok" | "error" | "info";
}

export type Theme = "dark" | "light";

interface Store {
  theme: Theme;
  toggleTheme: () => void;
  module: ModuleKey;
  tabs: Tab[];
  activeTab: string | null;
  workspace: string;
  collection: Collection;
  environments: EnvironmentFile;
  history: ResponseSnapshot[];
  reports: ReportListItem[];
  responses: Record<string, ResponseSnapshot>;
  baselines: Record<string, string>;
  toasts: Toast[];

  runConfig: RunConfig;
  selectedIds: string[];
  runResults: TestItemResult[];
  runSummary: RunSummary | null;
  runId: string | null;

  benchConfig: BenchConfig;
  benchTicks: TimeBucket[];
  benchReport: BenchReport | null;
  benchId: string | null;
  benchTarget: RequestIR | null;
  benchCompare: BenchDiff | null;
  selectedReportIds: string[];

  proxyStatus: ProxyStatus;
  proxyPort: number;
  proxyFilter: CaptureFilter;
  captures: CapturedExchange[];

  setModule: (module: ModuleKey) => void;
  openTab: (tab: Tab) => void;
  closeTab: (id: string) => void;
  setActiveTab: (id: string) => void;
  updateRequest: (id: string, next: RequestIR) => void;
  hydrate: (snapshot: WorkspaceSnapshot) => void;
  toast: (text: string, kind?: Toast["kind"]) => void;
  dismissToast: (id: string) => void;

  setResponse: (response: ResponseSnapshot) => void;
  setBaseline: (id: string, body: string) => void;

  setRunConfig: (config: RunConfig) => void;
  setSelectedIds: (ids: string[]) => void;
  pushRunItem: (item: TestItemResult) => void;
  setRunSummary: (summary: RunSummary) => void;
  setRunId: (id: string | null) => void;

  setBenchConfig: (config: BenchConfig) => void;
  pushTick: (bucket: TimeBucket) => void;
  setBenchReport: (report: BenchReport) => void;
  setBenchId: (id: string | null) => void;
  setBenchTarget: (target: RequestIR | null) => void;
  setBenchCompare: (diff: BenchDiff) => void;
  toggleReportSelection: (id: string) => void;
  refreshReports: () => Promise<void>;

  setProxyStatus: (status: ProxyStatus) => void;
  setProxyPort: (port: number) => void;
  setProxyFilter: (filter: CaptureFilter) => void;
  pushCapture: (exchange: CapturedExchange) => void;
  setCaptures: (captures: CapturedExchange[]) => void;
}

const defaultRunConfig: RunConfig = {
  mode: { type: "parallel", concurrency: 5 },
  stop_on_failure: false,
  env: {},
};

const defaultBenchConfig: BenchConfig = {
  vus: 10,
  mode: { type: "duration", seconds: 10 },
  assertions_enabled: false,
};

function initialTheme(): Theme {
  if (typeof window === "undefined") return "dark";
  const saved = window.localStorage.getItem("apiforge-theme");
  return saved === "light" ? "light" : "dark";
}

export const useStore = create<Store>((set, get) => ({
  theme: initialTheme(),
  toggleTheme: () => {
    const next: Theme = get().theme === "dark" ? "light" : "dark";
    try {
      window.localStorage.setItem("apiforge-theme", next);
    } catch {
      /* localStorage 不可用时仅切换本次会话 */
    }
    set({ theme: next });
  },
  module: "debugger",
  tabs: [],
  activeTab: null,
  workspace: "",
  collection: { version: 1, name: "Default", folders: [], requests: [] },
  environments: { version: 1, active_id: "", environments: [] },
  history: [],
  reports: [],
  responses: {},
  baselines: {},
  toasts: [],

  runConfig: defaultRunConfig,
  selectedIds: [],
  runResults: [],
  runSummary: null,
  runId: null,

  benchConfig: defaultBenchConfig,
  benchTicks: [],
  benchReport: null,
  benchId: null,
  benchTarget: null,
  benchCompare: null,
  selectedReportIds: [],

  proxyStatus: { enabled: false, port: 8888, system_proxy_enabled: false, captured: 0 },
  proxyPort: 8888,
  proxyFilter: { only_api: true, domain: null, method: null, status: null, keyword: null },
  captures: [],

  setModule: (module) => set({ module }),
  openTab: (tab) =>
    set((state) => {
      const exists = state.tabs.some((t) => t.id === tab.id);
      return {
        tabs: exists ? state.tabs : [...state.tabs, tab],
        activeTab: tab.id,
        module: tab.module,
      };
    }),
  closeTab: (id) =>
    set((state) => {
      const tabs = state.tabs.filter((tab) => tab.id !== id);
      return {
        tabs,
        activeTab: state.activeTab === id ? tabs.at(-1)?.id ?? null : state.activeTab,
      };
    }),
  setActiveTab: (id) =>
    set((state) => ({
      activeTab: id,
      module: state.tabs.find((tab) => tab.id === id)?.module ?? state.module,
    })),
  updateRequest: (id, next) =>
    set((state) => ({
      tabs: state.tabs.map((tab) => (tab.id === id ? { ...tab, request: next, title: next.name } : tab)),
    })),
  hydrate: (snapshot) =>
    set((state) => ({
      workspace: snapshot.workspace,
      collection: snapshot.collection,
      environments: snapshot.environments,
      history: snapshot.recent_history,
      reports: snapshot.reports,
      proxyStatus: snapshot.proxy,
      proxyPort: snapshot.proxy.port,
      runConfig: {
        ...state.runConfig,
        env: snapshot.environments.active_id
          ? snapshot.environments.environments.find((e) => e.id === snapshot.environments.active_id)?.variables
              .reduce<Record<string, string>>((acc, v) => {
                acc[v.key] = v.value;
                return acc;
              }, {}) ?? {}
          : {},
      },
    })),
  toast: (text, kind = "info") => {
    const id = crypto.randomUUID();
    set((state) => ({ toasts: [...state.toasts, { id, text, kind }] }));
    setTimeout(() => get().dismissToast(id), 4200);
  },
  dismissToast: (id) => set((state) => ({ toasts: state.toasts.filter((t) => t.id !== id) })),

  setResponse: (response) =>
    set((state) => ({ responses: { ...state.responses, [response.request_id]: response } })),
  setBaseline: (id, body) => set((state) => ({ baselines: { ...state.baselines, [id]: body } })),

  setRunConfig: (runConfig) => set({ runConfig }),
  setSelectedIds: (selectedIds) => set({ selectedIds }),
  pushRunItem: (item) => set((state) => ({ runResults: [...state.runResults, item] })),
  setRunSummary: (runSummary) => set({ runSummary }),
  setRunId: (runId) => set({ runId }),

  setBenchConfig: (benchConfig) => set({ benchConfig }),
  pushTick: (bucket) => set((state) => ({ benchTicks: [...state.benchTicks.slice(-119), bucket] })),
  setBenchReport: (benchReport) => set({ benchReport }),
  setBenchId: (benchId) => set({ benchId }),
  setBenchTarget: (benchTarget) => set({ benchTarget }),
  setBenchCompare: (benchCompare) => set({ benchCompare }),
  toggleReportSelection: (id) =>
    set((state) => ({
      selectedReportIds: state.selectedReportIds.includes(id)
        ? state.selectedReportIds.filter((item) => item !== id)
        : [...state.selectedReportIds, id].slice(-2),
    })),
  refreshReports: async () => {
    try {
      const reports = await api.listBenchReports();
      set({ reports });
    } catch {
      /* 后端未启动时静默 */
    }
  },

  setProxyStatus: (proxyStatus) => set({ proxyStatus }),
  setProxyPort: (proxyPort) => set({ proxyPort }),
  setProxyFilter: (proxyFilter) => set({ proxyFilter }),
  pushCapture: (exchange) => set((state) => ({ captures: [exchange, ...state.captures].slice(0, 1000) })),
  setCaptures: (captures) => set({ captures }),
}));

export function newRequestTab(request?: RequestIR): Tab {
  const ir = request ?? emptyRequest();
  return { id: `req:${ir.id}`, module: "debugger", title: ir.name, request: ir };
}
