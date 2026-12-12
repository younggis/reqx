/** @type {import('tailwindcss').Config} */
export default {
  content: ["./index.html", "./src/**/*.{ts,tsx}"],
  theme: {
    extend: {
      colors: {
        shell: "var(--c-shell)",
        panel: "var(--c-panel)",
        panel2: "var(--c-panel2)",
        elevated: "var(--c-elevated)",
        edge: "var(--c-edge)",
        accent: "var(--c-accent)",
        accent2: "var(--c-accent-2)",
        muted: "var(--c-muted)",
        ok: "var(--c-ok)",
        bad: "var(--c-bad)",
        warn: "var(--c-warn)",
      },
      fontFamily: {
        sans: ["Inter", "-apple-system", "BlinkMacSystemFont", "Segoe UI", "Microsoft YaHei", "sans-serif"],
        mono: ["JetBrains Mono", "Fira Code", "ui-monospace", "Cascadia Code", "Consolas", "monospace"],
      },
      boxShadow: {
        pop: "var(--shadow-pop)",
        glow: "0 0 20px rgba(99, 102, 241, 0.25)",
      },
    },
  },
  plugins: [],
};
