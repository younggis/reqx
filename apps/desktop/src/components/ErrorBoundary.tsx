import { Component, type ReactNode } from "react";

interface Props {
  children: ReactNode;
  onReset: () => void;
}

interface State {
  error: Error | null;
}

/** 捕获渲染异常，避免单个页面崩溃导致整个应用白屏。 */
export class ErrorBoundary extends Component<Props, State> {
  state: State = { error: null };

  static getDerivedStateFromError(error: Error): State {
    return { error };
  }

  componentDidCatch(error: Error) {
    console.error("UI render error:", error);
  }

  render() {
    if (this.state.error) {
      return (
        <div className="h-full flex items-center justify-center p-6">
          <div className="panel-card p-5 max-w-xl w-full">
            <div className="text-bad font-semibold mb-2">页面渲染出错</div>
            <pre className="mono text-[11px] whitespace-pre-wrap mb-4 text-bad">
              {String(this.state.error.message || this.state.error)}
            </pre>
            <button
              className="btn-primary"
              onClick={() => {
                this.setState({ error: null });
                this.props.onReset();
              }}
            >
              关闭当前标签并返回
            </button>
          </div>
        </div>
      );
    }
    return this.props.children;
  }
}
