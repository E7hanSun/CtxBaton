import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import "./App.css";

interface HealthStatus {
  app: string;
  version: string;
  status: string;
}

function App() {
  const [health, setHealth] = useState<HealthStatus | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    invoke<HealthStatus>("health_check")
      .then(setHealth)
      .catch((err) => setError(String(err)));
  }, []);

  return (
    <main className="min-h-screen bg-slate-950 text-slate-100 flex items-center justify-center p-8">
      <div className="max-w-xl w-full rounded-2xl border border-slate-800 bg-slate-900/70 p-8 shadow-xl space-y-6">
        <div className="space-y-2">
          <div className="inline-flex items-center gap-2 rounded-full border border-emerald-500/30 bg-emerald-500/10 px-3 py-1 text-xs font-medium text-emerald-300">
            Phase 1 MVP Scaffold
          </div>
          <h1 className="text-3xl font-semibold tracking-tight text-white">
            CtxBaton
          </h1>
          <p className="text-sm text-slate-400">
            Cross-IDE Context Hub for Claude Code, OpenAI Codex, and Google
            Antigravity.
          </p>
        </div>

        <div className="rounded-xl border border-slate-800 bg-slate-950/70 p-4 text-sm">
          <div className="text-xs uppercase tracking-wider text-slate-500 mb-2">
            Rust Backend IPC Status
          </div>
          {health ? (
            <div className="flex items-center justify-between text-slate-200">
              <span>
                {health.app} v{health.version}
              </span>
              <span className="text-emerald-400 font-medium">
                ● {health.status}
              </span>
            </div>
          ) : error ? (
            <div className="text-amber-400">
              Preview mode (outside Tauri runtime): {error}
            </div>
          ) : (
            <div className="text-slate-400">Checking backend...</div>
          )}
        </div>
      </div>
    </main>
  );
}

export default App;
