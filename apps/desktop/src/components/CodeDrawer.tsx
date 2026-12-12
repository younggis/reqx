import { useEffect, useState } from "react";
import { ClipboardPaste, Copy, X } from "lucide-react";
import { api } from "../lib/ipc";
import { useStore } from "../store";
import type { CodegenTarget, RequestIR } from "../types";
import { CodeViewer } from "./CodeViewer";

const targets: { value: CodegenTarget; label: string }[] = [
  { value: "curl", label: "Linux cURL" },
  { value: "python_requests", label: "Python (requests)" },
  { value: "python_httpx", label: "Python (httpx)" },
  { value: "js_fetch", label: "JavaScript (fetch)" },
  { value: "js_axios", label: "JavaScript (axios)" },
];

interface Props {
  request: RequestIR;
  onSync: (ir: RequestIR) => void;
  onClose: () => void;
  initialMode?: "generate" | "paste";
  initialPaste?: string;
}

export function CodeDrawer({ request, onSync, onClose, initialMode = "generate", initialPaste = "" }: Props) {
  const toast = useStore((s) => s.toast);
  const [target, setTarget] = useState<CodegenTarget>("curl");
  const [code, setCode] = useState("");
  const [paste, setPaste] = useState(initialPaste);
  const [mode, setMode] = useState<"generate" | "paste">(initialMode);

  useEffect(() => {
    setMode(initialMode);
    setPaste(initialPaste);
  }, [initialMode, initialPaste]);

  useEffect(() => {
    let cancelled = false;
    api
      .generateCode(request, target)
      .then((text) => {
        if (!cancelled) setCode(text);
      })
      .catch((err) => toast(String(err), "error"));
    return () => {
      cancelled = true;
    };
  }, [request, target, toast]);

  const parse = async () => {
    try {
      const ir = await api.parseClipboard(paste);
      onSync(ir);
      toast("已解析代码并同步回表单", "ok");
      setMode("generate");
    } catch (err) {
      toast(String(err), "error");
    }
  };

  return (
    <div className="absolute inset-y-0 right-0 z-20 w-[560px] bg-panel border-l border-edge shadow-2xl flex flex-col">
      <div className="row px-3 py-2 border-b border-edge">
        <strong>智能粘贴 / 代码互转</strong>
        <div className="grow" />
        <button onClick={() => setMode(mode === "generate" ? "paste" : "generate")}>
          {mode === "generate" ? <ClipboardPaste size={14} /> : <Copy size={14} />}
          <span className="ml-1">{mode === "generate" ? "反向粘贴" : "生成代码"}</span>
        </button>
        <button onClick={onClose} title="关闭">
          <X size={14} />
        </button>
      </div>

      {mode === "generate" ? (
        <>
          <div className="row gap-1 p-2 border-b border-edge flex-wrap">
            {targets.map((item) => (
              <button
                key={item.value}
                className={target === item.value ? "btn-primary" : ""}
                onClick={() => setTarget(item.value)}
              >
                {item.label}
              </button>
            ))}
            <div className="grow" />
            <button
              onClick={async () => {
                try {
                  await navigator.clipboard.writeText(code);
                  toast("已复制代码片段", "ok");
                } catch {
                  toast("剪贴板不可用", "error");
                }
              }}
            >
              <Copy size={13} className="inline mr-1" />复制
            </button>
          </div>
          <div className="p-2 grow scroll">
            <CodeViewer value={code} contentType="text/x-python" height="calc(100vh - 180px)" />
          </div>
        </>
      ) : (
        <div className="p-3 grow flex flex-col gap-2">
          <p className="muted">
            粘贴 cURL / fetch / axios / Python requests / httpx / 原始 HTTP 报文 / 带参 URL，
            自动嗅探并填充表单。浏览器噪声 Header 会自动降噪。
          </p>
          <textarea
            className="grow w-full mono"
            placeholder={"curl -X POST 'https://api.example.com/v1' -H 'Content-Type: application/json' -d '{\"a\":1}'"}
            value={paste}
            onChange={(e) => setPaste(e.target.value)}
          />
          <button className="btn-primary" onClick={parse} disabled={!paste.trim()}>
            同步回表单
          </button>
        </div>
      )}
    </div>
  );
}
