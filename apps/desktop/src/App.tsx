import { useEffect, useRef, useState } from "react";
import {
  AlertTriangle,
  Bug,
  CheckCircle2,
  ChevronDown,
  Command,
  Copy,
  Database,
  FileCode2,
  Folder,
  Gauge,
  History,
  Info,
  Moon,
  Network,
  PanelLeftClose,
  PanelLeftOpen,
  PlayCircle,
  Plus,
  Radar,
  Search,
  Settings2,
  Sun,
  Trash2,
  X,
} from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { Bench } from "./components/Bench";
import { CommandPalette, type PaletteCommand } from "./components/CommandPalette";
import { Debugger } from "./components/Debugger";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { NetDiag } from "./components/NetDiag";
import { CodecMenu, HostsMenu } from "./components/StatusMenus";
import { Proxy } from "./components/Proxy";
import { Runner } from "./components/Runner";
import { Settings } from "./components/Settings";
import { api, isTauri, onBenchDone, onBenchTick, onProxyCaptured, onRunnerDone, onRunnerItem } from "./lib/ipc";
import { newRequestTab, useStore, type ModuleKey } from "./store";
import { fromStored, normalizeRequest, type RequestIR } from "./types";

const modules: { key: ModuleKey; label: string; icon: LucideIcon }[] = [
  { key: "debugger", label: "接口调试", icon: Bug },
  { key: "runner", label: "批量测试", icon: PlayCircle },
  { key: "bench", label: "性能压测", icon: Gauge },
  { key: "proxy", label: "网络抓包", icon: Network },
  { key: "netdiag", label: "网络诊断", icon: Radar },
  { key: "settings", label: "环境与设置", icon: Settings2 },
];

const moduleTitle: Record<ModuleKey, string> = {
  debugger: "接口调试器",
  runner: "批量测试",
  bench: "性能压测",
  proxy: "网络抓包",
  netdiag: "网络诊断",
  settings: "环境与设置",
};

const moduleIcon = Object.fromEntries(modules.map((item) => [item.key, item.icon])) as Record<ModuleKey, LucideIcon>;

const modKey = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform) ? "⌘" : "Ctrl";

function statusClass(status: number): string {
  if (status >= 200 && status < 300) return "s-2xx";
  if (status >= 300 && status < 400) return "s-3xx";
  if (status >= 400 && status < 500) return "s-4xx";
  if (status >= 500) return "s-5xx";
  return "s-err";
}

function App() {
  const hydrate = useStore((s) => s.hydrate);
  const toast = useStore((s) => s.toast);
  const tabs = useStore((s) => s.tabs);
  const activeTab = useStore((s) => s.activeTab);
  const setActiveTab = useStore((s) => s.setActiveTab);
  const closeTab = useStore((s) => s.closeTab);
  const openTab = useStore((s) => s.openTab);
  const collection = useStore((s) => s.collection);
  const environments = useStore((s) => s.environments);
  const history = useStore((s) => s.history);
  const setResponse = useStore((s) => s.setResponse);
  const setBenchTarget = useStore((s) => s.setBenchTarget);
  const toasts = useStore((s) => s.toasts);
  const dismissToast = useStore((s) => s.dismissToast);
  const proxyStatus = useStore((s) => s.proxyStatus);
  const runId = useStore((s) => s.runId);
  const benchId = useStore((s) => s.benchId);
  const theme = useStore((s) => s.theme);
  const toggleTheme = useStore((s) => s.toggleTheme);
  const [sidebarWidth, setSidebarWidth] = useState(264);
  const [sidebarCollapsed, setSidebarCollapsed] = useState(false);
  const [sidebarQuery, setSidebarQuery] = useState("");
  const [renaming, setRenaming] = useState<{ id: string; value: string } | null>(null);
  const [statusMenu, setStatusMenu] = useState<"hosts" | "codec" | "env" | null>(null);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const searchRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    document.documentElement.classList.toggle("light", theme === "light");
    // 同步原生标题栏主题，避免深色标题栏配浅色界面。
    if (isTauri()) {
      void import("@tauri-apps/api/window")
        .then(({ getCurrentWindow }) => getCurrentWindow().setTheme(theme))
        .catch(() => undefined);
    }
  }, [theme]);

  useEffect(() => {
    const handler = (event: KeyboardEvent) => {
      const mod = event.ctrlKey || event.metaKey;
      if (mod && event.key.toLowerCase() === "k") {
        event.preventDefault();
        setPaletteOpen((open) => !open);
      } else if (mod && event.key.toLowerCase() === "f") {
        event.preventDefault();
        searchRef.current?.focus();
      } else if (mod && event.key.toLowerCase() === "t") {
        event.preventDefault();
        const tab = newRequestTab();
        useStore.getState().openTab(tab);
        useStore.getState().setActiveTab(tab.id);
      }
    };
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, []);

  const createRequest = () => {
    const tab = newRequestTab();
    openTab(tab);
    setActiveTab(tab.id);
  };

  useEffect(() => {
    if (useStore.getState().tabs.length === 0) {
      const first = newRequestTab();
      openTab(first);
      useStore.getState().setActiveTab(first.id);
    }
    api.loadWorkspace().then(hydrate).catch((err) => toast(String(err), "error"));
    void useStore.getState().refreshReports();
    const unlisteners: Array<() => void> = [];
    void onRunnerItem((item) => useStore.getState().pushRunItem(item)).then((fn) => unlisteners.push(fn));
    void onRunnerDone((summary) => {
      useStore.getState().setRunSummary(summary);
      toast(`测试完成：${summary.passed}/${summary.total} 通过`, "ok");
    }).then((fn) => unlisteners.push(fn));
    void onBenchTick((bucket) => useStore.getState().pushTick(bucket)).then((fn) => unlisteners.push(fn));
    void onBenchDone((report) => {
      useStore.getState().setBenchReport(report);
      useStore.getState().setBenchId(null);
      void useStore.getState().refreshReports();
      toast(`压测完成：${report.total_requests} 请求，QPS ${report.qps.toFixed(1)}`, "ok");
    }).then((fn) => unlisteners.push(fn));
    void onProxyCaptured((exchange) => useStore.getState().pushCapture(exchange)).then((fn) => unlisteners.push(fn));

    const toBench = (event: Event) => {
      const request = (event as CustomEvent<RequestIR>).detail;
      setBenchTarget(request);
      const id = "mod:bench";
      openTab({ id, module: "bench", title: "性能压测" });
    };
    window.addEventListener("apiforge:send-to-bench", toBench);
    return () => {
      unlisteners.forEach((fn) => fn());
      window.removeEventListener("apiforge:send-to-bench", toBench);
    };
  }, [hydrate, openTab, setBenchTarget, toast]);

  const activateModule = (module: ModuleKey) => {
    if (module === "debugger") {
      const existing = tabs.find((tab) => tab.module === "debugger" && tab.request);
      if (existing) {
        setActiveTab(existing.id);
      } else {
        createRequest();
      }
      return;
    }
    openTab({ id: `mod:${module}`, module, title: moduleTitle[module] });
  };

  const startResize = (event: React.MouseEvent) => {
    event.preventDefault();
    const startX = event.clientX;
    const startWidth = sidebarWidth;
    const move = (e: MouseEvent) => setSidebarWidth(Math.min(520, Math.max(180, startWidth + e.clientX - startX)));
    const up = () => {
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
    };
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
  };

  const switchEnvironment = async (id: string) => {
    try {
      await api.setActiveEnvironment(id);
      const snapshot = await api.loadWorkspace();
      hydrate(snapshot);
      const env = snapshot.environments.environments.find((item) => item.id === snapshot.environments.active_id);
      if (env) {
        useStore.getState().setRunConfig({
          ...useStore.getState().runConfig,
          env: Object.fromEntries(env.variables.map((variable) => [variable.key, variable.value])),
        });
      }
      toast(`已切换环境：${env?.name ?? id}`, "ok");
    } catch (err) {
      toast(String(err), "error");
    }
  };

  const importFromClipboard = async () => {
    try {
      const text = await navigator.clipboard.readText();
      if (!text.trim()) {
        toast("剪贴板为空", "error");
        return;
      }
      const existing = tabs.find((tab) => tab.module === "debugger" && tab.request);
      if (existing) setActiveTab(existing.id);
      else createRequest();
      window.setTimeout(() => {
        window.dispatchEvent(new CustomEvent("apiforge:smart-paste", { detail: text }));
      }, 80);
    } catch {
      toast("无法读取剪贴板", "error");
    }
  };

  const active = tabs.find((tab) => tab.id === activeTab);
  const activeEnv = environments.environments.find((env) => env.id === environments.active_id);

  const q = sidebarQuery.trim().toLowerCase();
  const matches = (name: string, url = "") => !q || name.toLowerCase().includes(q) || url.toLowerCase().includes(q);
  const commitRename = async (item: (typeof collection.requests)[number], ir: RequestIR) => {
    const pending = renaming;
    setRenaming(null);
    const name = pending?.value.trim();
    if (!pending || pending.id !== item.id || !name || name === ir.name) return;
    try {
      const next = { ...ir, name };
      useStore.setState({ collection: await api.saveCollectionItem(next, item.folder_id) });
      if (tabs.some((tab) => tab.id === `req:${ir.id}`)) {
        useStore.getState().updateRequest(`req:${ir.id}`, next);
      }
      toast("已重命名接口", "ok");
    } catch (err) {
      toast(String(err), "error");
    }
  };

  const requestNode = (item: (typeof collection.requests)[number], depth = 0) => {
    const ir = fromStored(item);
    if (!matches(item.name, ir.url)) return null;
    return (
      <div
        key={item.id}
        className="tree-item row group"
        style={{ paddingLeft: 8 + depth * 14 }}
        draggable
        onDragStart={(e) => {
          e.dataTransfer.setData("text/apiforge-request", item.id);
          e.dataTransfer.effectAllowed = "move";
        }}
        onDragOver={(e) => {
          if (e.dataTransfer.types.includes("text/apiforge-request")) {
            e.preventDefault();
            e.dataTransfer.dropEffect = "move";
          }
        }}
        onDrop={async (e) => {
          e.preventDefault();
          const draggedId = e.dataTransfer.getData("text/apiforge-request");
          if (!draggedId || draggedId === item.id) return;
          const ids = collection.requests
            .filter((r) => r.folder_id === item.folder_id && r.id !== draggedId)
            .map((r) => r.id);
          ids.splice(ids.indexOf(item.id), 0, draggedId);
          try {
            useStore.setState({ collection: await api.reorderRequests(item.folder_id, ids) });
          } catch (err) { toast(String(err), "error"); }
        }}
        onClick={() => {
          const tab = newRequestTab(ir);
          openTab(tab);
          setActiveTab(tab.id);
        }}
      >
        <span className={`method method-${ir.method} w-11 shrink-0`}>{ir.method}</span>
        {renaming?.id === item.id ? (
          <input
            autoFocus
            className="grow"
            value={renaming.value}
            onClick={(e) => e.stopPropagation()}
            onChange={(e) => setRenaming({ id: item.id, value: e.target.value })}
            onBlur={() => void commitRename(item, ir)}
            onKeyDown={(e) => {
              if (e.key === "Enter") (e.target as HTMLInputElement).blur();
              if (e.key === "Escape") setRenaming(null);
            }}
          />
        ) : (
          <span
            className="grow truncate"
            title="双击重命名"
            onDoubleClick={(e) => {
              e.stopPropagation();
              setRenaming({ id: item.id, value: ir.name });
            }}
          >{ir.name}</span>
        )}
        <button
          className="opacity-0 group-hover:opacity-100 p-0.5 border-0 bg-transparent"
          title="复制接口"
          onClick={async (e) => {
            e.stopPropagation();
            try {
              const copy = { ...ir, id: crypto.randomUUID(), name: `${ir.name} Copy` };
              useStore.setState({ collection: await api.saveCollectionItem(copy, item.folder_id) });
              toast("已复制接口", "ok");
            } catch (err) { toast(String(err), "error"); }
          }}
        ><Copy size={12} /></button>
        <button
          className="opacity-0 group-hover:opacity-100 p-0.5 border-0 bg-transparent"
          title="删除接口"
          onClick={async (e) => {
            e.stopPropagation();
            try {
              useStore.setState({ collection: await api.deleteCollectionItem(item.id) });
              toast("已删除接口", "ok");
            } catch (err) { toast(String(err), "error"); }
          }}
        ><Trash2 size={12} /></button>
      </div>
    );
  };

  const folderNode = (folder: (typeof collection.folders)[number], depth: number) => {
    const children = collection.folders.filter((f) => f.parent_id === folder.id);
    const requests = collection.requests.filter((r) => r.folder_id === folder.id);
    const visible = !q
      || folder.name.toLowerCase().includes(q)
      || requests.some((r) => matches(r.name, fromStored(r).url));
    if (!visible) return null;
    return (
      <div key={folder.id}>
        <div className="tree-item row font-semibold text-[11.5px]" style={{ paddingLeft: 8 + depth * 14 }}>
          <ChevronDown size={12} className="muted" />
          <Folder size={12} className="muted" />
          <span className="truncate">{folder.name}</span>
          <span className="muted text-[9px] font-mono ml-auto">{requests.length || ""}</span>
        </div>
        {children.map((child) => folderNode(child, depth + 1))}
        {requests.map((item) => requestNode(item, depth + 1))}
      </div>
    );
  };

  const sidebar = () => {
    switch (active?.module ?? "debugger") {
      case "debugger":
        return (
          <>
            <div className="workspace-card" onClick={() => activateModule("settings")} title="本地连接设置">
              <span className="node-dot" />
              <div className="grow min-w-0">
                <div className="text-[11px] font-semibold truncate">Local Workspace</div>
                <div className="muted text-[9.5px] truncate">SQLite · TOML · 本地优先</div>
              </div>
              <Database size={13} className="muted shrink-0" />
            </div>
            <div className="object-header">
              <span className="truncate">集合 · {collection.name}</span>
              <button className="icon-btn" title="新建请求" onClick={createRequest}>
                <Plus size={13} />
              </button>
            </div>
            <div className="search-capsule">
              <Search size={13} className="muted shrink-0" />
              <input
                ref={searchRef}
                placeholder="搜索请求…"
                value={sidebarQuery}
                onChange={(e) => setSidebarQuery(e.target.value)}
              />
              <kbd>{modKey} F</kbd>
            </div>
            <div className="tree-item row font-semibold text-[11.5px] mt-1">
              <ChevronDown size={12} className="muted" />
              <Folder size={12} className="muted" />
              Collections
            </div>
            {collection.folders.filter((folder) => !folder.parent_id).map((folder) => folderNode(folder, 0))}
            {collection.requests.filter((r) => !r.folder_id).map((item) => requestNode(item))}
            {q && collection.requests.every((r) => !matches(r.name, fromStored(r).url)) && (
              <div className="muted px-3 py-2 text-[11px]">未找到匹配请求</div>
            )}
            <div className="object-header mt-3">
              <span className="row"><History size={11} className="mr-1" />最近响应</span>
              <span className="font-mono text-[9px]">{history.length}</span>
            </div>
            {history.slice(0, 30).map((item) => (
              <div key={item.id} className="tree-item group text-[11px]" onClick={() => {
                setResponse(item);
                const tabId = `req:${item.request_id}`;
                if (tabs.some((tab) => tab.id === tabId)) {
                  // 已打开过：切回原 Tab，而不是无反应。
                  setActiveTab(tabId);
                } else {
                  openTab({
                    id: tabId,
                    module: "debugger",
                    title: item.request_name,
                    request: normalizeRequest({
                      id: item.request_id,
                      name: item.request_name,
                      method: item.method,
                      url: item.url,
                    }),
                  });
                }
              }}>
                <span className={`status-pill ${statusClass(item.status)}`}>{item.status || "ERR"}</span>
                <span className="grow truncate">{item.request_name}</span>
                <span className="muted text-[9px] font-mono opacity-0 group-hover:opacity-100 transition-opacity">{item.duration_ms}ms</span>
              </div>
            ))}
            {history.length === 0 && <div className="muted px-3 py-2 text-[11px]">暂无响应记录</div>}
          </>
        );
      case "runner":
        return (
          <div className="p-3">
            <div className="object-header px-0 mb-2">任务状态</div>
            <div className="kpi mb-2"><div className="kpi-label">当前 Run ID</div><div className="mono text-[11px] truncate">{runId ?? "未启动"}</div></div>
            <p className="muted text-[11px] leading-relaxed">支持并发/串行模式、变量提取链、遇错即停与仅重跑失败项。结果由后端实时推送。</p>
          </div>
        );
      case "bench":
        return (
          <div className="p-3">
            <div className="object-header px-0 mb-2">压测状态</div>
            <div className="kpi mb-2"><div className="kpi-label">当前 Bench ID</div><div className="mono text-[11px] truncate">{benchId ?? "空闲"}</div></div>
            <p className="muted text-[11px] leading-relaxed">从调试器点击“发送到压测”，配置 VUs 与模式后启动；历史报告可对比并导出单文件 HTML。</p>
          </div>
        );
      case "proxy":
        return (
          <div className="p-3">
            <div className="object-header px-0 mb-2">代理状态</div>
            <div className="kpi mb-2">
              <div className="kpi-label">监听</div>
              <div className="kpi-value">{proxyStatus.enabled ? `:${proxyStatus.port}` : "关闭"}</div>
            </div>
            <p className="muted text-[11px] leading-relaxed">默认仅看 API 流量；右键抓包记录可发送到调试器、加入集合、复制代码或创建 Map Local 规则。</p>
          </div>
        );
      case "netdiag":
        return (
          <div className="p-3">
            <div className="object-header px-0 mb-2">网络诊断</div>
            <p className="muted text-[11px] leading-relaxed">连通性监测、HTTP 瀑布图、DNS/TLS/CORS、IP/子网/端口、UDP/Traceroute/TCP 与 Webhook Echo Server。</p>
          </div>
        );
      case "settings":
        return (
          <div className="p-3">
            <div className="object-header px-0 mb-2">环境</div>
            {environments.environments.map((env) => (
              <div key={env.id} className="tree-item row">
                <span className="grow truncate">{env.name}</span>
                {env.id === environments.active_id && <span className="badge badge-ok">激活</span>}
              </div>
            ))}
            {environments.environments.length === 0 && <div className="muted text-[11px]">暂无环境</div>}
          </div>
        );
    }
  };

  const commands: PaletteCommand[] = [
    { id: "new-request", title: "新建请求", group: "操作", icon: Plus, run: createRequest },
    { id: "import-clipboard", title: "从剪贴板导入请求", group: "操作", icon: FileCode2, keywords: "paste curl fetch python", run: () => void importFromClipboard() },
    { id: "virtual-hosts", title: "打开虚拟 Hosts", group: "操作", icon: Network, run: () => setStatusMenu("hosts") },
    { id: "codec", title: "打开编解码工具", group: "操作", icon: Command, run: () => setStatusMenu("codec") },
    { id: "toggle-theme", title: theme === "dark" ? "切换到浅色主题" : "切换到深色主题", group: "操作", icon: theme === "dark" ? Sun : Moon, run: toggleTheme },
    ...modules.map((item) => ({
      id: `go-${item.key}`,
      title: `前往：${item.label}`,
      group: "导航",
      icon: item.icon,
      run: () => activateModule(item.key),
    })),
    ...environments.environments.map((env) => ({
      id: `env-${env.id}`,
      title: `切换环境：${env.name}`,
      group: "环境",
      icon: Database,
      subtitle: env.id === environments.active_id ? "当前" : undefined,
      run: () => void switchEnvironment(env.id),
    })),
    ...collection.requests.map((item) => {
      const ir = fromStored(item);
      return {
        id: `request-${item.id}`,
        title: ir.name,
        group: "请求",
        icon: FileCode2,
        subtitle: `${ir.method} ${ir.url}`,
        keywords: ir.url,
        run: () => {
          const tab = newRequestTab(ir);
          openTab(tab);
          setActiveTab(tab.id);
        },
      };
    }),
  ];

  return (
    <div className="h-full flex flex-col select-none">
      <div className="flex grow min-h-0">
        <nav className="activity-bar">
          <div className="brand-mark mb-2" title="ApiForge">A</div>
          {modules.map((item) => {
            const Icon = item.icon;
            const isActive = active?.module === item.key;
            return (
              <button
                key={item.key}
                aria-label={item.label}
                data-tip={item.label}
                className={`activity-btn ${isActive ? "active" : ""}`}
                onClick={() => activateModule(item.key)}
              >
                <Icon size={18} strokeWidth={1.8} />
              </button>
            );
          })}
        </nav>

        {!sidebarCollapsed && (
          <aside className="sidebar" style={{ width: sidebarWidth }}>
            <div className="grow scroll">{sidebar()}</div>
          </aside>
        )}
        {!sidebarCollapsed && (
          <div
            className="w-1 cursor-col-resize bg-edge hover:bg-accent transition-colors"
            onMouseDown={startResize}
          />
        )}

        <main className="grow min-w-0 flex flex-col bg-shell">
          <div className="tab-bar">
            <button
              className="icon-btn shrink-0 h-full rounded-none border-r border-edge"
              title={sidebarCollapsed ? "展开侧栏" : "折叠侧栏"}
              onClick={() => setSidebarCollapsed(!sidebarCollapsed)}
            >
              {sidebarCollapsed ? <PanelLeftOpen size={15} /> : <PanelLeftClose size={15} />}
            </button>
            <div className="tab-strip grow" onWheel={(event) => {
              const strip = event.currentTarget;
              if (Math.abs(event.deltaY) > Math.abs(event.deltaX)) strip.scrollLeft += event.deltaY;
            }}>
              {tabs.map((tab) => {
                const Icon = moduleIcon[tab.module];
                return (
                  <div
                    key={tab.id}
                    className={`tab ${activeTab === tab.id ? "active" : ""}`}
                    onClick={() => setActiveTab(tab.id)}
                    onAuxClick={(event) => {
                      if (event.button === 1) {
                        event.preventDefault();
                        closeTab(tab.id);
                      }
                    }}
                  >
                    {tab.module === "debugger" && tab.request
                      ? <span className={`method-dot method-${tab.request.method}`} />
                      : <Icon size={13} className="shrink-0" />}
                    <span className="truncate">{tab.title}</span>
                    <button className="tab-close" onClick={(e) => {
                      e.stopPropagation();
                      closeTab(tab.id);
                    }}><X size={11} /></button>
                  </div>
                );
              })}
            </div>
            <button className="tab-add" title={`新建请求 (${modKey}+T)`} onClick={createRequest}>
              <Plus size={14} />
            </button>
          </div>
          <div className="grow min-h-0 relative">
            <ErrorBoundary
              key={activeTab ?? "none"}
              onReset={() => {
                if (activeTab) closeTab(activeTab);
              }}
            >
            {active?.module === "debugger" && active.request ? (
              <Debugger
                key={active.id}
                request={active.request}
                tabId={active.id}
                onChange={(next) => useStore.getState().updateRequest(active.id, next)}
              />
            ) : active?.module === "runner" ? <Runner />
              : active?.module === "bench" ? <Bench />
                : active?.module === "proxy" ? <Proxy />
                  : active?.module === "netdiag" ? <NetDiag />
                    : active?.module === "settings" ? <Settings />
                    : (
                      <div className="h-full flex items-center justify-center text-muted">
                        <div className="text-center">
                          <div className="text-2xl mb-2 font-semibold text-[var(--text-strong)]">ApiForge</div>
                          <div>从左侧选择模块，或从集合打开一个接口。</div>
                        </div>
                      </div>
                    )}
            </ErrorBoundary>
          </div>
        </main>
      </div>

      <footer className="status-bar">
        <span className="status-item" onClick={() => activateModule("settings")} title="本地工作区">
          <Database size={11} className="text-accent2" />
          <span className="mono">Local</span>
        </span>
        <span className="status-sep" />
        <span className="status-item" title="代理状态" onClick={() => activateModule("proxy")}>
          <span className={`breathing-dot ${proxyStatus.enabled ? "on" : ""}`} />
          Proxy {proxyStatus.enabled ? `ON :${proxyStatus.port}` : "OFF"}
        </span>
        <span className="relative">
          <button className="status-item border-0 bg-transparent" title="切换环境" onClick={() => setStatusMenu(statusMenu === "env" ? null : "env")}>
            {activeEnv ? `Env · ${activeEnv.name}` : "Env · 未选择"}
          </button>
          {statusMenu === "env" && (
            <div className="absolute bottom-full right-0 mb-1 w-[230px] panel-card p-1 z-40">
              <div className="px-2 py-1 text-[9.5px] uppercase tracking-wider muted border-b border-edge mb-1">切换环境</div>
              {environments.environments.map((env) => (
                <div
                  key={env.id}
                  className={`tree-item row text-[11.5px] ${env.id === environments.active_id ? "selected" : ""}`}
                  onClick={() => {
                    setStatusMenu(null);
                    if (env.id !== environments.active_id) void switchEnvironment(env.id);
                  }}
                >
                  <span className="grow truncate">{env.name}</span>
                  {env.id === environments.active_id && <CheckCircle2 size={11} />}
                </div>
              ))}
              {environments.environments.length === 0 && <div className="muted text-[11px] px-2 py-1.5">暂无环境</div>}
            </div>
          )}
        </span>
        <span className="status-item" title="后台任务">
          后台 {runId ? "1" : "0"} runner / {benchId ? "1" : "0"} bench
        </span>
        <div className="grow" />
        <button className="status-item border-0 bg-transparent" title="打开命令面板" onClick={() => setPaletteOpen(true)}>
          <Command size={11} /> {modKey} K
        </button>
        <span className="relative">
          <button className="status-item border-0 bg-transparent" title="虚拟 Hosts 分组" onClick={() => setStatusMenu(statusMenu === "hosts" ? null : "hosts")}>
            Hosts
          </button>
          {statusMenu === "hosts" && <HostsMenu onClose={() => setStatusMenu(null)} />}
        </span>
        <span className="relative">
          <button className="status-item border-0 bg-transparent" title="编解码工具" onClick={() => setStatusMenu(statusMenu === "codec" ? null : "codec")}>
            编解码
          </button>
          {statusMenu === "codec" && <CodecMenu onClose={() => setStatusMenu(null)} />}
        </span>
        <button className="status-item border-0 bg-transparent" title="切换深色/浅色主题" onClick={toggleTheme}>
          {theme === "dark" ? <Sun size={11} /> : <Moon size={11} />}
          {theme === "dark" ? "深色" : "浅色"}
        </button>
        <span className="status-item mono text-[9.5px]">ApiForge v0.1.0</span>
      </footer>

      <CommandPalette open={paletteOpen} commands={commands} onClose={() => setPaletteOpen(false)} />

      <div className="fixed bottom-8 right-4 z-50 flex flex-col gap-2">
        {toasts.map((item) => (
          <div
            key={item.id}
            className={`toast ${
              item.kind === "ok" ? "toast-ok" : item.kind === "error" ? "toast-error" : "toast-info"
            }`}
            onClick={() => dismissToast(item.id)}
          >
            {item.kind === "ok"
              ? <CheckCircle2 size={14} className="shrink-0 mt-0.5" />
              : item.kind === "error"
                ? <AlertTriangle size={14} className="shrink-0 mt-0.5" />
                : <Info size={14} className="shrink-0 mt-0.5" />}
            <span className="grow">{item.text}</span>
          </div>
        ))}
      </div>
    </div>
  );
}

export default App;
