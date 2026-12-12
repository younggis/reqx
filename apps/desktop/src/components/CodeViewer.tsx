import CodeMirror from "@uiw/react-codemirror";
import { json } from "@codemirror/lang-json";
import { xml } from "@codemirror/lang-xml";
import { html } from "@codemirror/lang-html";
import { EditorView } from "@codemirror/view";
import { useStore } from "../store";

interface Props {
  value: string;
  contentType?: string;
  readOnly?: boolean;
  height?: string;
  onChange?: (value: string) => void;
}

const monoStack = "'JetBrains Mono', 'Fira Code', ui-monospace, 'Cascadia Code', Consolas, monospace";

const darkTheme = EditorView.theme({
  "&": { backgroundColor: "#18181b", color: "#d4d4d8", fontSize: "12px" },
  ".cm-content": { fontFamily: monoStack },
  ".cm-gutters": { backgroundColor: "#18181b", color: "#52525b", border: "none" },
  ".cm-activeLine": { backgroundColor: "#202024" },
  ".cm-activeLineGutter": { backgroundColor: "#202024" },
  ".cm-selectionBackground, ::selection": { backgroundColor: "rgba(99, 102, 241, 0.3)" },
  "&.cm-focused .cm-cursor": { borderLeftColor: "#818cf8" },
});

const lightTheme = EditorView.theme({
  "&": { backgroundColor: "#ffffff", color: "#3f3f46", fontSize: "12px" },
  ".cm-content": { fontFamily: monoStack },
  ".cm-gutters": { backgroundColor: "#fafafa", color: "#a1a1aa", border: "none" },
  ".cm-activeLine": { backgroundColor: "#f4f4f5" },
  ".cm-activeLineGutter": { backgroundColor: "#f4f4f5" },
  "&.cm-focused .cm-cursor": { borderLeftColor: "#4f46e5" },
});

export function CodeViewer({ value, contentType = "", readOnly = true, height = "420px", onChange }: Props) {
  const theme = useStore((s) => s.theme);
  let extensions: import("@codemirror/state").Extension[] = [theme === "light" ? lightTheme : darkTheme];
  const ct = contentType.toLowerCase();
  if (ct.includes("json")) extensions = [...extensions, json()];
  else if (ct.includes("xml")) extensions = [...extensions, xml()];
  else if (ct.includes("html")) extensions = [...extensions, html()];

  return (
    <div className="border border-edge rounded overflow-hidden">
      <CodeMirror
        value={value.length > 5_000_000 ? value.slice(0, 5_000_000) : value}
        height={height}
        theme={theme === "light" ? "light" : "dark"}
        extensions={extensions}
        readOnly={readOnly}
        editable={!readOnly}
        onChange={onChange}
        basicSetup={{ foldGutter: true, searchKeymap: true, lineNumbers: true }}
      />
      {value.length > 5_000_000 && (
        <div className="p-2 text-bad bg-shell border-t border-edge">
          响应体超过 5MB，已截断显示以防止界面卡死。可在响应工具栏「保存响应」导出完整内容。
        </div>
      )}
    </div>
  );
}
