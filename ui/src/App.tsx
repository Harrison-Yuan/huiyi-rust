import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api } from "./api";
import { RecordsView } from "./RecordsView";
import { SettingsView } from "./SettingsView";
import type {
  AiProvider,
  AppInfo,
  AppSettings,
  MicPayload,
  ProviderPreset,
  Session,
  SessionSummary,
} from "./types";

type View = "records" | "settings";

function readError(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  return String(error);
}

function newProvider(preset: ProviderPreset | undefined): AiProvider | null {
  if (!preset) return null;
  const random = globalThis.crypto?.randomUUID?.() ?? Math.random().toString(16).slice(2);
  return {
    id: random.replace(/-/g, "").slice(0, 10),
    preset: preset.id,
    name: preset.name,
    baseUrl: preset.baseUrl,
    model: preset.models[0] ?? "",
  };
}

export function App() {
  const [view, setView] = useState<View>("records");
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [presets, setPresets] = useState<ProviderPreset[]>([]);
  const [providerDraft, setProviderDraft] = useState<AiProvider | null>(null);
  const [keyInput, setKeyInput] = useState("");
  const [hasKey, setHasKey] = useState(false);
  const [models, setModels] = useState<string[]>([]);
  const [busy, setBusy] = useState<string | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const [sessions, setSessions] = useState<SessionSummary[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [session, setSession] = useState<Session | null>(null);
  const [loading, setLoading] = useState(true);

  const [micOn, setMicOn] = useState(false);
  const [micLevel, setMicLevel] = useState(0);
  const [micError, setMicError] = useState<string | null>(null);
  const [systemAudioOn, setSystemAudioOn] = useState(false);
  const [systemAudioLevel, setSystemAudioLevel] = useState(0);
  const [systemAudioError, setSystemAudioError] = useState<string | null>(null);

  useEffect(() => {
    void (async () => {
      try {
        const [nextInfo, nextSettings, nextSessions, nextPresets] = await Promise.all([
          api.appInfo(),
          api.loadSettings(),
          api.listSessions(),
          api.providerPresets(),
        ]);
        setInfo(nextInfo);
        setSettings(nextSettings);
        setSessions(nextSessions);
        setPresets(nextPresets);

        const active =
          nextSettings.providers.find(
            (provider) => provider.id === nextSettings.activeProviderId,
          ) ?? nextSettings.providers[0];
        setProviderDraft(
          active ??
            newProvider(
              nextPresets.find((preset) => preset.id === "deepseek") ?? nextPresets[0],
            ),
        );

        if (nextSessions[0]) {
          setSelectedId(nextSessions[0].id);
          setSession(await api.getSession(nextSessions[0].id));
        }
      } catch (reason) {
        setError(readError(reason));
      } finally {
        setLoading(false);
      }
    })();
  }, []);

  useEffect(() => {
    const id = providerDraft?.id;
    if (!id) {
      setHasKey(false);
      return;
    }
    api
      .hasProviderKey(id)
      .then(setHasKey)
      .catch(() => setHasKey(false));
  }, [providerDraft?.id]);

  useEffect(() => {
    if (!message) return;
    const timer = window.setTimeout(() => setMessage(null), 5000);
    return () => window.clearTimeout(timer);
  }, [message]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let disposed = false;
    listen<MicPayload>("mic-event", (event) => {
      if (event.payload.error) {
        setMicError(event.payload.error);
        setMicOn(false);
        setMicLevel(0);
      } else if (event.payload.level != null) {
        setMicLevel(event.payload.level);
      }
    })
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
      })
      .catch(() => {});
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let disposed = false;
    listen<MicPayload>("system-audio-event", (event) => {
      if (event.payload.error) {
        setSystemAudioError(event.payload.error);
        setSystemAudioOn(false);
        setSystemAudioLevel(0);
      } else if (event.payload.level != null) {
        setSystemAudioLevel(event.payload.level);
      }
    })
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
      })
      .catch(() => {});
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  const patchSettings = (patch: Partial<AppSettings>) => {
    setSettings((previous) => (previous ? { ...previous, ...patch } : previous));
  };

  const patchProvider = (patch: Partial<AiProvider>) => {
    setProviderDraft((previous) => (previous ? { ...previous, ...patch } : previous));
  };

  const selectSession = async (id: string) => {
    setSelectedId(id);
    setSession(null);
    setLoading(true);
    try {
      setSession(await api.getSession(id));
    } catch (reason) {
      setError(readError(reason));
    } finally {
      setLoading(false);
    }
  };

  const refresh = async (preferId?: string) => {
    setLoading(true);
    try {
      const list = await api.refreshSessions();
      setSessions(list);
      const nextId =
        preferId ??
        (selectedId && list.some((item) => item.id === selectedId)
          ? selectedId
          : list[0]?.id ?? null);
      setSelectedId(nextId);
      setSession(nextId ? await api.getSession(nextId) : null);
    } catch (reason) {
      setError(readError(reason));
    } finally {
      setLoading(false);
    }
  };

  const createDemo = async () => {
    setLoading(true);
    try {
      const created = await api.createDemoSession();
      await refresh(created.id);
      setMessage("示例会议已创建");
    } catch (reason) {
      setError(readError(reason));
    } finally {
      setLoading(false);
    }
  };

  const requireDraft = (): AiProvider => {
    if (!providerDraft) throw new Error("还没有设置 AI 服务");
    return providerDraft;
  };

  const ensureKey = async (provider: AiProvider) => {
    const key = keyInput.trim();
    if (!key) return;
    await api.saveProviderKey(provider.id, key);
    setHasKey(true);
    setKeyInput("");
  };

  const saveKey = async () => {
    try {
      const provider = requireDraft();
      if (!keyInput.trim()) {
        setError("先粘贴 API Key");
        return;
      }
      setBusy("正在保存密钥…");
      await api.saveProviderKey(provider.id, keyInput.trim());
      setHasKey(true);
      setKeyInput("");
      setMessage("密钥已保存到 macOS Keychain");
    } catch (reason) {
      setError(readError(reason));
    } finally {
      setBusy(null);
    }
  };

  const deleteKey = async () => {
    try {
      const provider = requireDraft();
      setBusy("正在删除密钥…");
      await api.deleteProviderKey(provider.id);
      setHasKey(false);
      setMessage("密钥已删除");
    } catch (reason) {
      setError(readError(reason));
    } finally {
      setBusy(null);
    }
  };

  const checkProvider = async () => {
    try {
      const provider = requireDraft();
      setBusy("正在检查连接…");
      await ensureKey(provider);
      await api.checkProvider(provider);
      setMessage("连接成功，模型和密钥都可用");
    } catch (reason) {
      setError(readError(reason));
    } finally {
      setBusy(null);
    }
  };

  const fetchModels = async () => {
    try {
      const provider = requireDraft();
      setBusy("正在获取模型列表…");
      await ensureKey(provider);
      const list = await api.fetchModels(provider);
      setModels(list);
      if (list[0]) patchProvider({ model: list[0] });
      setMessage(`获取到 ${list.length} 个模型`);
    } catch (reason) {
      setError(readError(reason));
    } finally {
      setBusy(null);
    }
  };

  const saveSettings = async () => {
    if (!settings || !providerDraft) return;
    try {
      setBusy("正在保存设置…");
      const providers = [
        ...settings.providers.filter((provider) => provider.id !== providerDraft.id),
        providerDraft,
      ];
      const next = { ...settings, providers, activeProviderId: providerDraft.id };
      await api.saveSettings(next);
      setSettings(next);
      setMessage("设置已保存");
    } catch (reason) {
      setError(readError(reason));
    } finally {
      setBusy(null);
    }
  };

  const selectProvider = (provider: AiProvider) => {
    setProviderDraft(provider);
    setKeyInput("");
    setModels([]);
    setMessage(null);
  };

  const changePreset = (presetId: string) => {
    const preset = presets.find((item) => item.id === presetId);
    if (!preset) return;
    setModels([]);
    setProviderDraft((previous) =>
      previous
        ? {
            ...previous,
            preset: preset.id,
            name: preset.name,
            baseUrl: preset.baseUrl,
            model: preset.models[0] ?? "",
          }
        : newProvider(preset),
    );
  };

  const newProviderFromDefault = () => {
    const preset =
      presets.find((item) => item.id === "deepseek") ?? presets[0];
    const provider = newProvider(preset);
    if (!provider) return;
    setProviderDraft(provider);
    setKeyInput("");
    setModels([]);
    setMessage(null);
  };

  const toggleMic = async () => {
    try {
      if (micOn) {
        await api.stopMic();
        setMicOn(false);
        setMicLevel(0);
      } else {
        setMicError(null);
        await api.startMic();
        setMicOn(true);
      }
    } catch (reason) {
      setMicError(readError(reason));
      setMicOn(false);
    }
  };

  const toggleSystemAudio = async () => {
    try {
      if (systemAudioOn) {
        await api.stopSystemAudio();
        setSystemAudioOn(false);
        setSystemAudioLevel(0);
      } else {
        setSystemAudioError(null);
        await api.startSystemAudio();
        setSystemAudioOn(true);
      }
    } catch (reason) {
      setSystemAudioError(readError(reason));
      setSystemAudioOn(false);
    }
  };

  const openDataDir = () => {
    api.openDataDir().catch((reason) => setError(readError(reason)));
  };

  return (
    <div className="app-shell">
      <aside className="sidebar">
        <div className="brand">
          <span className="brand-mark">译</span>
          <span className="brand-text">
            <b>会译</b>
            <small>Rust · Tauri</small>
          </span>
        </div>

        <nav className="nav">
          <button
            className={`nav-item ${view === "records" ? "active" : ""}`}
            onClick={() => setView("records")}
          >
            <span>会议记录</span>
            <span className="nav-count">{sessions.length}</span>
          </button>
          <button
            className={`nav-item ${view === "settings" ? "active" : ""}`}
            onClick={() => setView("settings")}
          >
            <span>设置</span>
          </button>
          <button className="nav-item disabled" disabled>
            <span>实时面板</span>
            <small>下一阶段</small>
          </button>
        </nav>

        <div className="sidebar-footer">
          <div className="status-row">
            <span className={`status-dot ${micOn || systemAudioOn ? "on" : ""}`} />
            <span>
              {systemAudioOn
                ? "系统声音监听中"
                : micOn
                  ? "麦克风监听中"
                  : "空闲"}
            </span>
          </div>
          <div className="footer-meta">
            {info ? `${info.platform} · 内核 ${info.version}` : "正在读取…"}
          </div>
          <button className="ghost small" onClick={openDataDir}>
            打开数据目录
          </button>
        </div>
      </aside>

      <main className="workspace">
        {error && (
          <div className="banner error global">
            <span>{error}</span>
            <button onClick={() => setError(null)}>关闭</button>
          </div>
        )}

        {loading && !settings ? (
          <div className="loading">正在加载会译…</div>
        ) : view === "records" ? (
          <RecordsView
            sessions={sessions}
            selectedId={selectedId}
            session={session}
            loading={loading}
            onSelect={(id) => void selectSession(id)}
            onRefresh={() => void refresh()}
            onCreateDemo={() => void createDemo()}
          />
        ) : settings ? (
          <SettingsView
            settings={settings}
            presets={presets}
            providerDraft={providerDraft}
            keyInput={keyInput}
            hasKey={hasKey}
            models={models}
            busy={busy}
            message={message}
            error={error}
            info={info}
            micOn={micOn}
            micLevel={micLevel}
            micError={micError}
            systemAudioOn={systemAudioOn}
            systemAudioLevel={systemAudioLevel}
            systemAudioError={systemAudioError}
            onChange={patchSettings}
            onSelectProvider={selectProvider}
            onProviderChange={patchProvider}
            onPresetChange={changePreset}
            onKeyInput={setKeyInput}
            onSaveKey={() => void saveKey()}
            onDeleteKey={() => void deleteKey()}
            onCheck={() => void checkProvider()}
            onFetchModels={() => void fetchModels()}
            onSave={() => void saveSettings()}
            onOpenDataDir={openDataDir}
            onToggleMic={() => void toggleMic()}
            onToggleSystemAudio={() => void toggleSystemAudio()}
            onNewProvider={newProviderFromDefault}
          />
        ) : null}

        {message && (
          <div className="toast">
            <span>{message}</span>
            <button onClick={() => setMessage(null)}>×</button>
          </div>
        )}
      </main>
    </div>
  );
}
