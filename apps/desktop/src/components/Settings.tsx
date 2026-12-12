import { useEffect, useRef, useState } from "react";
import { FileUp, Plus, Trash2 } from "lucide-react";
import { api } from "../lib/ipc";
import { useStore } from "../store";
import { countImportedRequests, type Environment, type EnvVar } from "../types";

export function Settings() {
  const toast = useStore((s) => s.toast);
  const workspace = useStore((s) => s.workspace);
  const environments = useStore((s) => s.environments);
  const hydrate = useStore((s) => s.hydrate);
  const setRunConfig = useStore((s) => s.setRunConfig);
  const [activeId, setActiveId] = useState<string | null>(null);
  const [spec, setSpec] = useState("");
  const [importName, setImportName] = useState("");
  const fileRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!activeId && environments.environments.length) {
      setActiveId(environments.active_id || environments.environments[0].id);
    }
  }, [environments, activeId]);

  const current: Environment | undefined = environments.environments.find((env) => env.id === activeId);

  const reload = async () => {
    hydrate(await api.loadWorkspace());
    const active = await api.loadWorkspace();
    const env = active.environments.environments.find((e) => e.id === active.environments.active_id);
    if (env) {
      setRunConfig({
        ...useStore.getState().runConfig,
        env: env.variables.reduce<Record<string, string>>((acc, v) => {
          acc[v.key] = v.value;
          return acc;
        }, {}),
      });
    }
  };

  const saveEnv = async (next: Environment) => {
    try {
      const file = await api.saveEnvironment(next);
      useStore.setState({ environments: file });
      toast("环境已保存", "ok");
    } catch (err) {
      toast(String(err), "error");
    }
  };

  const updateVar = (index: number, patch: Partial<EnvVar>) => {
    if (!current) return;
    const variables = current.variables.map((item, i) => (i === index ? { ...item, ...patch } : item));
    void saveEnv({ ...current, variables });
  };

  return (
    <div className="h-full scroll p-4 flex flex-col gap-4">
      <section>
        <h2 className="text-base font-semibold mb-2">工作区</h2>
        <div className="kpi">
          <div className="kpi-label">本地数据目录（TOML + SQLite，Git 友好）</div>
          <div className="mono">{workspace || "加载中…"}</div>
        </div>
      </section>

      <section className="border-t border-edge pt-3">
        <div className="row mb-2">
          <h2 className="text-base font-semibold">环境与变量</h2>
          <div className="grow" />
          <button onClick={async () => {
            const env: Environment = {
              id: crypto.randomUUID(),
              name: `Env ${environments.environments.length + 1}`,
              variables: [],
            };
            setActiveId(env.id);
            await saveEnv(env);
          }}><Plus size={13} className="inline mr-1" />新建环境</button>
        </div>
        <div className="flex gap-4">
          <div className="w-52 border-r border-edge pr-2">
            {environments.environments.map((env) => (
              <div
                key={env.id}
                className={`tree-item row ${activeId === env.id ? "selected" : ""}`}
                onClick={() => {
                  setActiveId(env.id);
                  void api.setActiveEnvironment(env.id).then(reload);
                }}
              >
                <span className="grow">{env.name}</span>
                {env.id === environments.active_id && <span className="badge badge-ok">激活</span>}
              </div>
            ))}
            {environments.environments.length === 0 && <div className="muted">暂无环境。</div>}
          </div>
          <div className="grow">
            {current ? (
              <>
                <div className="row mb-2">
                  <input className="grow" value={current.name} onChange={(e) => {
                    const next = { ...current, name: e.target.value };
                    useStore.setState({ environments: { ...environments, environments: environments.environments.map((x) => x.id === next.id ? next : x) } });
                  }} onBlur={() => void saveEnv(current)} />
                  <button onClick={() => void saveEnv(current)}>保存</button>
                </div>
                <table className="table">
                  <thead><tr><th>Key</th><th>Value</th><th>敏感</th><th></th></tr></thead>
                  <tbody>
                    {current.variables.map((item, i) => (
                      <tr key={i}>
                        <td><input className="mono w-full" value={item.key} onChange={(e) => updateVar(i, { key: e.target.value })} /></td>
                        <td><input className="mono w-full" type={item.secret ? "password" : "text"} value={item.value} onChange={(e) => updateVar(i, { value: e.target.value })} /></td>
                        <td><input type="checkbox" checked={item.secret} onChange={(e) => updateVar(i, { secret: e.target.checked })} /></td>
                        <td><button onClick={() => void saveEnv({ ...current, variables: current.variables.filter((_, index) => index !== i) })}><Trash2 size={13} /></button></td>
                      </tr>
                    ))}
                  </tbody>
                </table>
                <button className="mt-2" onClick={() => void saveEnv({
                  ...current,
                  variables: [...current.variables, { key: "", value: "", secret: false }],
                })}><Plus size={13} className="inline mr-1" />添加变量</button>
              </>
            ) : <div className="muted">选择或新建一个环境。</div>}
          </div>
        </div>
      </section>

      <section className="border-t border-edge pt-3">
        <h2 className="text-base font-semibold mb-2">导入 OpenAPI / Swagger / Postman</h2>
        <div className="row gap-2 mb-2">
          <input className="w-52" placeholder="集合名称（可选）" value={importName} onChange={(e) => setImportName(e.target.value)} />
          <input
            ref={fileRef}
            type="file"
            accept=".json,.yaml,.yml,.txt"
            className="hidden"
            onChange={(e) => {
              const file = e.target.files?.[0];
              if (file) void file.text().then(setSpec);
            }}
          />
          <button onClick={() => fileRef.current?.click()}><FileUp size={13} className="inline mr-1" />选择规范文件</button>
          <div className="grow" />
          <button className="btn-primary" disabled={!spec.trim()} onClick={async () => {
            try {
              const result = await api.importSpec(spec, importName || null);
              await reload();
              toast(`已导入 ${countImportedRequests(result)} 个接口（${result.format}）`, "ok");
              setSpec("");
            } catch (err) { toast(String(err), "error"); }
          }}>导入并生成集合</button>
        </div>
        <textarea
          className="w-full mono"
          style={{ height: 160 }}
          placeholder="粘贴 OpenAPI 3.0 / Swagger 2.0 JSON 或 YAML，或 Postman Collection v2.1 JSON"
          value={spec}
          onChange={(e) => setSpec(e.target.value)}
        />
      </section>
    </div>
  );
}
