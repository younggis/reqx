import { useEffect, useMemo, useState } from "react";
import { Plus, Trash2, X } from "lucide-react";
import { api } from "../lib/ipc";
import { base64Decode, base64Encode, dateToTimestamp, timestampToDate } from "../lib/codec";
import { useStore } from "../store";
import type { VirtualHostGroup } from "../types";

function Popover({ title, onClose, children }: { title: string; onClose: () => void; children: React.ReactNode }) {
  return (
    <div className="absolute bottom-full right-0 mb-1 w-[430px] panel-card shadow-pop z-40">
      <div className="row px-2 py-1.5 border-b border-edge">
        <strong className="grow text-[12px]">{title}</strong>
        <button className="p-0.5 border-0 bg-transparent" onClick={onClose}><X size={13} /></button>
      </div>
      <div className="p-2 max-h-[60vh] scroll">{children}</div>
    </div>
  );
}

/** 底部状态栏：虚拟 Hosts 分组切换与规则编辑。 */
export function HostsMenu({ onClose }: { onClose: () => void }) {
  const toast = useStore((s) => s.toast);
  const [groups, setGroups] = useState<VirtualHostGroup[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);

  useEffect(() => {
    api.loadVirtualHosts()
      .then((loaded) => {
        setGroups(loaded);
        setSelectedId(loaded[0]?.id ?? null);
      })
      .catch((err) => toast(String(err), "error"));
  }, [toast]);

  const persist = async (next: VirtualHostGroup[]) => {
    setGroups(next);
    try {
      setGroups(await api.saveVirtualHosts(next));
    } catch (err) {
      toast(String(err), "error");
    }
  };

  const selected = groups.find((group) => group.id === selectedId) ?? null;
  const updateGroup = (id: string, patch: Partial<VirtualHostGroup>) =>
    persist(groups.map((group) => (group.id === id ? { ...group, ...patch } : group)));

  return (
    <Popover title="虚拟 Hosts（仅对工具内请求生效）" onClose={onClose}>
      <div className="row mb-1">
        <span className="muted text-[11px] grow">勾选启用的分组，规则无需管理员权限。</span>
        <button onClick={() => {
          const group: VirtualHostGroup = {
            id: crypto.randomUUID(),
            name: `Group ${groups.length + 1}`,
            enabled: false,
            rules: [],
          };
          setSelectedId(group.id);
          void persist([...groups, group]);
        }}><Plus size={12} className="inline mr-1" />新建分组</button>
      </div>

      {groups.map((group) => (
        <div key={group.id} className={`tree-item row ${selectedId === group.id ? "selected" : ""}`} onClick={() => setSelectedId(group.id)}>
          <input type="checkbox" checked={group.enabled} onClick={(e) => e.stopPropagation()}
            onChange={(e) => void updateGroup(group.id, { enabled: e.target.checked })} />
          <span className="grow truncate">{group.name}</span>
          <span className="muted text-[10px]">{group.rules.length} 条</span>
          <button className="p-0.5 border-0 bg-transparent" title="删除分组" onClick={(e) => {
            e.stopPropagation();
            void persist(groups.filter((item) => item.id !== group.id));
            if (selectedId === group.id) setSelectedId(null);
          }}><Trash2 size={12} /></button>
        </div>
      ))}
      {groups.length === 0 && <div className="muted text-[11px] py-1">暂无分组，点击「新建分组」创建 Dev / Staging / Prod 等。</div>}

      {selected && (
        <div className="mt-2 border-t border-edge pt-2">
          <div className="row mb-1">
            <input className="grow" value={selected.name}
              onChange={(e) => void updateGroup(selected.id, { name: e.target.value })} />
            <button onClick={() => void updateGroup(selected.id, {
              rules: [...selected.rules, ["api.example.com", "127.0.0.1", true]],
            })}><Plus size={12} className="inline mr-1" />规则</button>
          </div>
          <table className="table">
            <thead><tr><th style={{ width: 28 }}></th><th>域名</th><th>IP</th><th style={{ width: 30 }}></th></tr></thead>
            <tbody>
              {selected.rules.map((rule, index) => (
                <tr key={index}>
                  <td><input type="checkbox" checked={rule[2]} onChange={(e) => {
                    const rules = selected.rules.map((r, i) => (i === index ? [r[0], r[1], e.target.checked] as [string, string, boolean] : r));
                    void updateGroup(selected.id, { rules });
                  }} /></td>
                  <td><input className="w-full mono" value={rule[0]} onChange={(e) => {
                    const rules = selected.rules.map((r, i) => (i === index ? [e.target.value, r[1], r[2]] as [string, string, boolean] : r));
                    void updateGroup(selected.id, { rules });
                  }} /></td>
                  <td><input className="w-full mono" value={rule[1]} onChange={(e) => {
                    const rules = selected.rules.map((r, i) => (i === index ? [r[0], e.target.value, r[2]] as [string, string, boolean] : r));
                    void updateGroup(selected.id, { rules });
                  }} /></td>
                  <td><button className="p-0.5 border-0 bg-transparent" onClick={() => void updateGroup(selected.id, {
                    rules: selected.rules.filter((_, i) => i !== index),
                  })}><Trash2 size={12} /></button></td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </Popover>
  );
}

type CodecMode = "base64" | "url" | "timestamp";

/** 底部状态栏：Base64 / URL / 时间戳 编解码快捷抽屉。 */
export function CodecMenu({ onClose }: { onClose: () => void }) {
  const toast = useStore((s) => s.toast);
  const [mode, setMode] = useState<CodecMode>("base64");
  const [encode, setEncode] = useState(true);
  const [input, setInput] = useState("");

  const output = useMemo(() => {
    if (!input.trim()) return "";
    try {
      if (mode === "base64") return encode ? base64Encode(input) : base64Decode(input);
      if (mode === "url") return encode ? encodeURIComponent(input) : decodeURIComponent(input);
      return encode ? dateToTimestamp(input) : timestampToDate(input);
    } catch (err) {
      return `转换失败：${String(err)}`;
    }
  }, [input, mode, encode]);

  return (
    <Popover title="编解码工具" onClose={onClose}>
      <div className="row gap-1 mb-2 flex-wrap">
        {(["base64", "url", "timestamp"] as CodecMode[]).map((item) => (
          <button key={item} className={mode === item ? "btn-primary" : ""} onClick={() => setMode(item)}>
            {item === "base64" ? "Base64" : item === "url" ? "URL" : "时间戳"}
          </button>
        ))}
        <div className="grow" />
        {mode !== "timestamp" && (
          <button onClick={() => setEncode(!encode)}>{encode ? "编码 →" : "解码 ←"}</button>
        )}
      </div>
      {mode === "timestamp" && (
        <div className="row gap-1 mb-2">
          <button className={encode ? "btn-primary" : ""} onClick={() => setEncode(true)}>日期 → 时间戳</button>
          <button className={!encode ? "btn-primary" : ""} onClick={() => setEncode(false)}>时间戳 → 日期</button>
        </div>
      )}
      <textarea
        className="w-full mono"
        style={{ height: 80 }}
        placeholder={mode === "timestamp" ? (encode ? "2026-01-01 08:00" : "1767225600") : "输入文本…"}
        value={input}
        onChange={(e) => setInput(e.target.value)}
      />
      <div className="muted text-[10px] mt-2 mb-1">输出</div>
      <pre className="mono text-[11px] whitespace-pre-wrap break-all panel-card p-2 min-h-10">{output}</pre>
      <button className="mt-2" disabled={!output} onClick={async () => {
        try {
          await navigator.clipboard.writeText(output);
          toast("已复制", "ok");
        } catch {
          toast("剪贴板不可用", "error");
        }
      }}>复制结果</button>
    </Popover>
  );
}
