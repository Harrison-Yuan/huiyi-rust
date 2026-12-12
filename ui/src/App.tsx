import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api } from "./api";
import { LiveView } from "./LiveView";
import { RecordsView } from "./RecordsView";
import { SetupView } from "./SetupView";
import { SettingsView } from "./SettingsView";
import { TodoView } from "./TodoView";
import type {
  ActivePlayback,
  AiProvider,
  AppInfo,
  AppSettings,
  AudioDevices,
  GlossaryTerm,
  LiveNotesPayload,
  MeetingEndedPayload,
  MeetingApp,
  MeetingMode,
  MeetingStartedPayload,
  MeetingStatePayload,
  MeetingStatus,
  MicPayload,
  MicUser,
  ModelFileStatus,
  MeetingNotes,
  NoteTemplate,
  NotesReadyPayload,
  PartialLine,
  ProviderPreset,
  RediarizedPayload,
  Session,
  SessionGroup,
  SessionSummary,
  TranscriptLine,
  VirtualMicInfo,
} from "./types";

type View = "records" | "live" | "todos" | "settings";

const MEDIA_PATTERN =
  /\.(wav|mp3|m4a|aac|flac|ogg|opus|wma|mp4|mov|mkv|webm|avi|wmv)$/i;

function readError(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  return String(error);
}

function newProvider(preset: ProviderPreset | undefined): AiProvider | null {
  if (!preset) return null;
  const random =
    globalThis.crypto?.randomUUID?.() ?? Math.random().toString(16).slice(2);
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
  // 事件回调里读不到最新的 settings，线下模式的判断走 ref。
  const roomModeRef = useRef(false);
  useEffect(() => {
    roomModeRef.current = settings?.meetingMode === "Room";
  }, [settings?.meetingMode]);
  const [presets, setPresets] = useState<ProviderPreset[]>([]);
  const [providerDraft, setProviderDraft] = useState<AiProvider | null>(null);
  const [keyInput, setKeyInput] = useState("");
  const [hasKey, setHasKey] = useState(false);
  const [models, setModels] = useState<string[]>([]);
  const [busy, setBusy] = useState<string | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const [sessions, setSessions] = useState<SessionSummary[]>([]);
  const [groups, setGroups] = useState<SessionGroup[]>([]);
  const [templates, setTemplates] = useState<NoteTemplate[]>([]);
  const [glossary, setGlossary] = useState<GlossaryTerm[]>([]);
  const [devices, setDevices] = useState<AudioDevices | null>(null);
  const [micInfo, setMicInfo] = useState<VirtualMicInfo | null>(null);
  const [previousInput, setPreviousInput] = useState<string | null>(null);
  const [pttOn, setPttOn] = useState(false);
  const pttActive = useRef(false);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [session, setSession] = useState<Session | null>(null);
  const [loading, setLoading] = useState(true);

  const [micOn, setMicOn] = useState(false);
  const [micLevel, setMicLevel] = useState(0);
  const [micError, setMicError] = useState<string | null>(null);
  const [systemAudioOn, setSystemAudioOn] = useState(false);
  const [systemAudioLevel, setSystemAudioLevel] = useState(0);
  const [systemAudioError, setSystemAudioError] = useState<string | null>(null);

  const [meeting, setMeeting] = useState<MeetingStatus>({
    state: "idle",
    sessionId: null,
    elapsedSeconds: 0,
    micEnabled: true,
  });
  const [meetingElapsed, setMeetingElapsed] = useState(0);
  const [meetingLines, setMeetingLines] = useState<TranscriptLine[]>([]);
  const [liveNotes, setLiveNotes] = useState<MeetingNotes | null>(null);
  const [modelStates, setModelStates] = useState<ModelFileStatus[]>([]);
  const [partials, setPartials] = useState<PartialLine[]>([]);
  const [meetingBusy, setMeetingBusy] = useState(false);
  const [meetingError, setMeetingError] = useState<string | null>(null);

  const [importing, setImporting] = useState(false);
  const [exportPath, setExportPath] = useState<string | null>(null);
  const [playing, setPlaying] = useState<ActivePlayback | null>(null);
  const [dropActive, setDropActive] = useState(false);
  const [meetingApps, setMeetingApps] = useState<MeetingApp[]>([]);
  const [micUsers, setMicUsers] = useState<MicUser[]>([]);
  const [detectDismissed, setDetectDismissed] = useState(false);
  const [snapshots, setSnapshots] = useState<
    Array<{ id: string; t: number; url: string }>
  >([]);
  const [snapshotBusy, setSnapshotBusy] = useState(false);

  // 主界面要用的数据：会议、模板、设备、当前配置。引导没走完时先不取，
  // 免得在用户还没授权时就去枚举麦克风。
  const loadWorkspace = useCallback(async (nextSettings: AppSettings) => {
    const [
      nextInfo,
      nextSessions,
      nextPresets,
      nextMeeting,
      nextTemplates,
      nextGroups,
      nextGlossary,
      nextDevices,
      nextMicInfo,
    ] = await Promise.all([
      api.appInfo(),
      api.listSessions(),
      api.providerPresets(),
      api.meetingStatus(),
      api.listTemplates(),
      api.listGroups(),
      api.listGlossary(),
      api.audioDevices(),
      api.virtualMicInfo(),
    ]);
    setInfo(nextInfo);
    setSessions(nextSessions);
    setPresets(nextPresets);
    setMeeting(nextMeeting);
    setTemplates(nextTemplates);
    setGroups(nextGroups);
    setGlossary(nextGlossary);
    setDevices(nextDevices);
    setMicInfo(nextMicInfo);
    setMeetingElapsed(nextMeeting.elapsedSeconds);
    if (nextMeeting.sessionId) {
      const live = await api.getSession(nextMeeting.sessionId);
      if (live) setMeetingLines(live.lines);
    }

    const active =
      nextSettings.providers.find(
        (provider) => provider.id === nextSettings.activeProviderId,
      ) ?? nextSettings.providers[0];
    setProviderDraft(
      active ??
        newProvider(
          nextPresets.find((preset) => preset.id === "deepseek") ??
            nextPresets[0],
        ),
    );

    if (nextSessions[0]) {
      setSelectedId(nextSessions[0].id);
      setSession(await api.getSession(nextSessions[0].id));
    }
  }, []);

  useEffect(() => {
    void (async () => {
      try {
        const nextSettings = await api.loadSettings();
        setSettings(nextSettings);
        if (!nextSettings.onboardingDone) return;
        await loadWorkspace(nextSettings);
      } catch (reason) {
        setError(readError(reason));
      } finally {
        setLoading(false);
      }
    })();
  }, [loadWorkspace]);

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

  useEffect(() => {
    let disposed = false;
    const stops: Array<() => void> = [];
    const add = (stop: Promise<() => void>) => {
      stop
        .then((unlisten) => {
          if (disposed) unlisten();
          else stops.push(unlisten);
        })
        .catch(() => {});
    };

    add(
      listen<MeetingStatePayload>("meeting-state", (event) => {
        setMeeting((previous) => ({ ...previous, state: event.payload.state }));
      }),
    );
    add(
      listen<MeetingStartedPayload>("meeting-started", (event) => {
        setMeeting((previous) => ({
          ...previous,
          state: "listening",
          sessionId: event.payload.sessionId,
        }));
        setMeetingLines([]);
        setPartials([]);
        setLiveNotes(null);
        setSnapshots([]);
        setMeetingElapsed(0);
        setMeetingError(null);
      }),
    );
    add(
      listen<TranscriptLine>("live-line", (event) => {
        const line = event.payload;
        setMeetingLines((previous) => {
          const exists = previous.some((item) => item.id === line.id);
          const next = exists
            ? previous.map((item) => (item.id === line.id ? line : item))
            : [...previous, line];
          next.sort((a, b) => a.t - b.t);
          return next;
        });
        // 线下会议整场只有一个麦克风通道，所有句子都用来清掉麦克风草稿。
        const source = roomModeRef.current
          ? "mic"
          : line.speaker === "me"
            ? "mic"
            : "system";
        setPartials((previous) =>
          previous.filter((partial) => partial.source !== source),
        );
      }),
    );
    add(
      listen<PartialLine>("partial", (event) => {
        const partial = event.payload;
        setPartials((previous) => [
          ...previous.filter((item) => item.source !== partial.source),
          partial,
        ]);
      }),
    );
    add(
      listen<LiveNotesPayload>("notes-live", (event) => {
        setLiveNotes(event.payload.notes);
      }),
    );
    add(
      listen<MeetingEndedPayload>("meeting-ended", () => {
        setPartials([]);
        setSnapshots([]);
        setMessage("会议已保存");
        api
          .refreshSessions()
          .then(setSessions)
          .catch(() => {});
      }),
    );
    add(
      listen<NotesReadyPayload>("notes-ready", (event) => {
        const sessionId = event.payload.sessionId;
        api
          .refreshSessions()
          .then(setSessions)
          .catch(() => {});
        api
          .getSession(sessionId)
          .then((latest) => {
            if (latest) {
              setSession((previous) =>
                previous && previous.id === sessionId ? latest : previous,
              );
              setLiveNotes(latest.notes ?? null);
            }
          })
          .catch(() => {});
        setMessage("会议纪要已生成");
      }),
    );
    add(
      listen<RediarizedPayload>("rediarized", (event) => {
        const sessionId = event.payload.sessionId;
        api
          .refreshSessions()
          .then(setSessions)
          .catch(() => {});
        api
          .getSession(sessionId)
          .then((latest) => {
            if (latest) {
              setSession((previous) =>
                previous && previous.id === sessionId ? latest : previous,
              );
            }
          })
          .catch(() => {});
        setMessage(`整场重新分人完成：${event.payload.speakers} 个声音`);
      }),
    );

    return () => {
      disposed = true;
      stops.forEach((stop) => stop());
    };
  }, []);

  // 识别模型是否就绪：没下载时在顶部提醒，并随下载完成自动刷新。
  useEffect(() => {
    const refresh = () => {
      api.modelStatus().then(setModelStates).catch(() => {});
    };
    refresh();
    let disposed = false;
    let stop: (() => void) | null = null;
    listen("model-ready", () => refresh())
      .then((unlisten) => {
        if (disposed) unlisten();
        else stop = unlisten;
      })
      .catch(() => {});
    return () => {
      disposed = true;
      stop?.();
    };
  }, []);

  useEffect(() => {
    if (meeting.state !== "listening") return;
    const timer = window.setInterval(
      () => setMeetingElapsed((previous) => previous + 1),
      1000,
    );
    return () => window.clearInterval(timer);
  }, [meeting.state]);

  // 按设置自动开关悬浮字幕窗：会议结束或选了「纪要」模式就收起来。
  useEffect(() => {
    const wanted =
      meeting.state !== "idle" && settings?.display === "Subtitles";
    const action = wanted ? api.subtitleShow() : api.subtitleHide();
    action.catch(() => {});
  }, [meeting.state, settings?.display]);

  // 看有没有正在运行的会议软件，开会前提示一下；顺带查麦克风有没有被它们占用。
  useEffect(() => {
    if (!settings?.meetingDetectPrompt) {
      setMeetingApps([]);
      setMicUsers([]);
      return;
    }
    let disposed = false;
    const poll = () => {
      Promise.all([api.meetingApps(), api.micUsage()])
        .then(([apps, usage]) => {
          if (disposed) return;
          setMeetingApps(apps);
          setMicUsers(usage.users);
        })
        .catch(() => {});
    };
    poll();
    const timer = window.setInterval(poll, 20000);
    return () => {
      disposed = true;
      window.clearInterval(timer);
    };
  }, [settings?.meetingDetectPrompt]);

  // 播放进度：播完就收起；暂停时留着进度条，方便继续。
  useEffect(() => {
    if (!playing) return;
    const timer = window.setInterval(() => {
      api
        .playbackStatus()
        .then((status) => {
          if (!status.playing && !status.paused) {
            setPlaying(null);
            return;
          }
          setPlaying((previous) =>
            previous
              ? {
                  ...previous,
                  paused: status.paused,
                  positionSeconds: status.positionSeconds,
                  durationSeconds: status.durationSeconds,
                }
              : previous,
          );
        })
        .catch(() => {});
    }, 500);
    return () => window.clearInterval(timer);
  }, [playing?.lineId]);

  // 按住右 Option 做同传：识别 → 翻译 → 朗读。
  useEffect(() => {
    const down = (event: KeyboardEvent) => {
      if (event.code !== "AltRight" || pttActive.current) return;
      event.preventDefault();
      pttActive.current = true;
      setPttOn(true);
      api.pttStart().catch((reason) => {
        pttActive.current = false;
        setPttOn(false);
        setError(readError(reason));
      });
    };
    const release = () => {
      if (!pttActive.current) return;
      pttActive.current = false;
      setPttOn(false);
      api
        .pttRelease()
        .then((result) => {
          if (!result) {
            setMessage("没有听到内容");
            return;
          }
          if (result.spoke) {
            setMessage(`同传：${result.translation ?? result.source}`);
          } else if (!result.translation) {
            setMessage(`翻译失败，未朗读：${result.source}`);
          } else {
            setMessage(`识别：${result.source}`);
          }
        })
        .catch((reason) => setError(readError(reason)));
    };
    const up = (event: KeyboardEvent) => {
      if (event.code !== "AltRight") return;
      event.preventDefault();
      release();
    };
    const blur = () => {
      if (!pttActive.current) return;
      pttActive.current = false;
      setPttOn(false);
      api.pttCancel().catch(() => {});
    };
    window.addEventListener("keydown", down);
    window.addEventListener("keyup", up);
    window.addEventListener("blur", blur);
    return () => {
      window.removeEventListener("keydown", down);
      window.removeEventListener("keyup", up);
      window.removeEventListener("blur", blur);
    };
  }, []);

  // 全局右 Option（原生 event tap）：任意前台应用里按住说话。
  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    listen<string>("ptt-hotkey", (event) => {
      if (event.payload === "press") {
        if (pttActive.current) return;
        pttActive.current = true;
        setPttOn(true);
        api.pttStart().catch((reason) => {
          pttActive.current = false;
          setPttOn(false);
          setError(readError(reason));
        });
      } else if (event.payload === "release") {
        if (!pttActive.current) return;
        pttActive.current = false;
        setPttOn(false);
        api
          .pttRelease()
          .then((result) => {
            if (!result) {
              setMessage("没有听到内容");
              return;
            }
            if (result.spoke) {
              setMessage(`同传：${result.translation ?? result.source}`);
            } else if (!result.translation) {
              setMessage(`翻译失败，未朗读：${result.source}`);
            } else {
              setMessage(`识别：${result.source}`);
            }
          })
          .catch((reason) => setError(readError(reason)));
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

  // 把音频/视频拖进窗口直接导入。
  useEffect(() => {
    let disposed = false;
    let stop: (() => void) | undefined;
    import("@tauri-apps/api/webview")
      .then(({ getCurrentWebview }) =>
        getCurrentWebview().onDragDropEvent((event) => {
          const payload = event.payload;
          if (payload.type === "enter" || payload.type === "over") {
            setDropActive(true);
          } else if (payload.type === "leave") {
            setDropActive(false);
          } else if (payload.type === "drop") {
            setDropActive(false);
            const path = payload.paths.find((item) => MEDIA_PATTERN.test(item));
            if (!path) {
              setError("拖进来的不是音频或视频文件");
              return;
            }
            void importFile(path);
          }
        }),
      )
      .then((unlisten) => {
        if (disposed) unlisten();
        else stop = unlisten;
      })
      .catch(() => {});
    return () => {
      disposed = true;
      stop?.();
    };
    // importFile 只依赖稳定的 setter 和 api，不需要重新注册。
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const patchSettings = (patch: Partial<AppSettings>) => {
    setSettings((previous) =>
      previous ? { ...previous, ...patch } : previous,
    );
  };

  const patchProvider = (patch: Partial<AiProvider>) => {
    setProviderDraft((previous) =>
      previous ? { ...previous, ...patch } : previous,
    );
  };

  const selectSession = async (id: string) => {
    setSelectedId(id);
    setSession(null);
    setExportPath(null);
    // 换一场会议时停掉上一场的播放，免得声音还在响却没有进度条。
    if (playing) {
      setPlaying(null);
      void api.stopPlayback().catch(() => {});
    }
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
      api
        .listGroups()
        .then(setGroups)
        .catch(() => {});
      const nextId =
        preferId ??
        (selectedId && list.some((item) => item.id === selectedId)
          ? selectedId
          : (list[0]?.id ?? null));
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
        ...settings.providers.filter(
          (provider) => provider.id !== providerDraft.id,
        ),
        providerDraft,
      ];
      const next = {
        ...settings,
        providers,
        activeProviderId: providerDraft.id,
      };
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
    const preset = presets.find((item) => item.id === "deepseek") ?? presets[0];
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

  /** 后端按设置里的会议形式决定麦克风怎么分人，点选就要立刻落盘。 */
  const selectMeetingMode = (mode: MeetingMode) => {
    if (!settings) return;
    const next = { ...settings, meetingMode: mode };
    setSettings(next);
    api.saveSettings(next).catch((reason) => setError(readError(reason)));
  };

  const startMeeting = async () => {
    setMeetingBusy(true);
    setMeetingError(null);
    try {
      const status = await api.startMeeting();
      setMeeting(status);
      setMeetingElapsed(status.elapsedSeconds);
      setMeetingLines([]);
      setPartials([]);
      setSnapshots([]);
      setView("live");
      setMessage("会议已开始");
    } catch (reason) {
      setMeetingError(readError(reason));
      setView("live");
    } finally {
      setMeetingBusy(false);
    }
  };

  const togglePauseMeeting = async () => {
    try {
      const next = await api.pauseMeeting(meeting.state === "listening");
      setMeeting((previous) => ({ ...previous, state: next }));
    } catch (reason) {
      setMeetingError(readError(reason));
    }
  };

  const stopMeeting = async () => {
    setMeetingBusy(true);
    try {
      const saved = await api.stopMeeting();
      setMeeting({
        state: "idle",
        sessionId: null,
        elapsedSeconds: 0,
        micEnabled: true,
      });
      setPartials([]);
      if (saved) {
        setSessions(await api.refreshSessions());
      } else {
        setMessage("没有听到内容，未保存会议");
      }
    } catch (reason) {
      setMeetingError(readError(reason));
    } finally {
      setMeetingBusy(false);
    }
  };

  const captureSnapshot = async () => {
    setSnapshotBusy(true);
    try {
      const created = await api.captureSnapshot();
      const url = await api.sessionSnapshotData(
        created.sessionId,
        created.snapshot.fileName,
      );
      setSnapshots((previous) => [
        ...previous,
        { id: created.snapshot.id, t: created.snapshot.t, url },
      ]);
      setMessage("截图已插入这场会议");
    } catch (reason) {
      const text = readError(reason);
      if (text.includes("取消")) setMessage("已取消截图");
      else setError(text);
    } finally {
      setSnapshotBusy(false);
    }
  };

  const toggleMeetingMic = async () => {
    try {
      const enabled = await api.setMeetingMic(!meeting.micEnabled);
      setMeeting((previous) => ({ ...previous, micEnabled: enabled }));
    } catch (reason) {
      setMeetingError(readError(reason));
    }
  };

  const openDataDir = () => {
    api.openDataDir().catch((reason) => setError(readError(reason)));
  };

  const refreshDevices = async () => {
    try {
      const [nextDevices, nextMicInfo] = await Promise.all([
        api.audioDevices(),
        api.virtualMicInfo(),
      ]);
      setDevices(nextDevices);
      setMicInfo(nextMicInfo);
    } catch (reason) {
      setError(readError(reason));
    }
  };

  const routeToVirtualMic = async () => {
    const target = devices?.virtualMic;
    if (!target) return;
    try {
      await api.setDefaultInput(target);
      setPreviousInput(devices?.defaultInput ?? null);
      setMessage(`默认输入已切到 ${target}`);
      await refreshDevices();
    } catch (reason) {
      setError(readError(reason));
    }
  };

  const restoreInput = async () => {
    if (!previousInput) return;
    try {
      await api.setDefaultInput(previousInput);
      setMessage(`默认输入已恢复到 ${previousInput}`);
      setPreviousInput(null);
      await refreshDevices();
    } catch (reason) {
      setError(readError(reason));
    }
  };

  const toggleSpeak = async (enabled: boolean) => {
    try {
      await api.setSpeakEnabled(enabled);
      patchSettings({ speakEnabled: enabled });
      setMessage(
        enabled
          ? "同声传译已打开：默认输入已切到虚拟麦克风"
          : "同声传译已关闭：默认输入已恢复",
      );
      await refreshDevices();
    } catch (reason) {
      setError(readError(reason));
    }
  };

  const openVirtualMicDownload = () => {
    api.openVirtualMicDownload().catch((reason) => setError(readError(reason)));
  };

  const importFile = async (path: string) => {
    setImporting(true);
    setMessage("正在导入，第一次会先加载模型…");
    try {
      const summary = await api.importMedia(path);
      const list = await api.refreshSessions();
      setSessions(list);
      setSelectedId(summary.id);
      setSession(await api.getSession(summary.id));
      setExportPath(null);
      setView("records");
      setMessage(`已导入 ${summary.displayTitle}，共 ${summary.lineCount} 句`);
    } catch (reason) {
      const message = readError(reason);
      if (message.includes("导入已取消")) {
        setMessage("已取消导入");
      } else {
        setError(message);
      }
    } finally {
      setImporting(false);
    }
  };

  const cancelImport = () => {
    setMessage("正在取消导入…");
    api.cancelImport().catch(() => {});
  };

  const pickAndImport = async () => {
    try {
      const path = await api.pickMediaFile();
      if (path) await importFile(path);
    } catch (reason) {
      setError(readError(reason));
    }
  };

  const exportSession = async (format: string) => {
    if (!session) return;
    try {
      const result = await api.exportSession(session.id, format);
      setExportPath(result.path);
      setMessage("已导出到下载文件夹");
    } catch (reason) {
      setError(readError(reason));
    }
  };

  const revealExport = (path: string) => {
    api.revealPath(path).catch((reason) => setError(readError(reason)));
  };

  const duplicateTemplate = async (id: string) => {
    try {
      const copy = await api.duplicateTemplate(id, "");
      setTemplates(await api.listTemplates());
      setSettings((previous) =>
        previous ? { ...previous, defaultTemplateId: copy.id } : previous,
      );
      setMessage(`已创建模板「${copy.name}」，可以改名字和关注点`);
    } catch (reason) {
      setError(readError(reason));
    }
  };

  const removeTemplate = async (id: string) => {
    try {
      await api.deleteTemplate(id);
      setTemplates(await api.listTemplates());
      setSettings((previous) =>
        previous && previous.defaultTemplateId === id
          ? { ...previous, defaultTemplateId: "general" }
          : previous,
      );
      setMessage("模板已删除");
    } catch (reason) {
      setError(readError(reason));
    }
  };

  const saveTemplate = async (template: NoteTemplate) => {
    try {
      const saved = await api.saveTemplate(template);
      setTemplates(await api.listTemplates());
      setMessage(`模板「${saved.name}」已保存`);
    } catch (reason) {
      setError(readError(reason));
    }
  };

  const saveGlossaryTerm = async (term: GlossaryTerm) => {
    try {
      setGlossary(await api.saveGlossaryTerm(term));
      setMessage(`词条「${term.term}」已保存`);
    } catch (reason) {
      setError(readError(reason));
    }
  };

  const deleteGlossaryTerm = async (term: string) => {
    try {
      setGlossary(await api.deleteGlossaryTerm(term));
      setMessage("词条已删除");
    } catch (reason) {
      setError(readError(reason));
    }
  };

  const togglePlayLine = async (line: TranscriptLine) => {
    if (!session) return;
    if (playing?.lineId === line.id) {
      // 同一句：在暂停与继续之间切换。
      try {
        const status = playing.paused
          ? await api.resumePlayback()
          : await api.pausePlayback();
        setPlaying({
          lineId: line.id,
          paused: status.paused,
          positionSeconds: status.positionSeconds,
          durationSeconds: status.durationSeconds,
        });
      } catch (reason) {
        setError(readError(reason));
      }
      return;
    }
    try {
      const status = await api.playSessionLine(session.id, line.t);
      setPlaying({
        lineId: line.id,
        paused: false,
        positionSeconds: status.positionSeconds,
        durationSeconds: status.durationSeconds,
      });
    } catch (reason) {
      setPlaying(null);
      setError(readError(reason));
    }
  };

  const stopPlayLine = async () => {
    await api.stopPlayback().catch(() => {});
    setPlaying(null);
  };

  const finishOnboarding = () => {
    if (!settings) return;
    const next = { ...settings, onboardingDone: true };
    setSettings(next);
    api.saveSettings(next).catch((reason) => setError(readError(reason)));
    // 引导里可能刚授权麦克风，进主界面顺手把设备和列表补齐。
    loadWorkspace(next).catch((reason) => setError(readError(reason)));
  };

  // 首次启动：先把权限和识别模型走完，未完成时不进主界面。
  if (settings && !settings.onboardingDone) {
    return (
      <SetupView
        settings={settings}
        platform={info?.platform}
        onFinish={finishOnboarding}
      />
    );
  }

  return (
    <div className="app-shell">
      <aside className="sidebar">
        <div className="brand">
          <img className="brand-mark" src="/meetra.svg" alt="Meetra" />
          <span className="brand-text">
            <b>会译</b>
            <small>Meetra · Rust</small>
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
            className={`nav-item ${view === "todos" ? "active" : ""}`}
            onClick={() => setView("todos")}
          >
            <span>待办中心</span>
          </button>
          <button
            className={`nav-item ${view === "settings" ? "active" : ""}`}
            onClick={() => setView("settings")}
          >
            <span>设置</span>
          </button>
          <button
            className={`nav-item ${view === "live" ? "active" : ""}`}
            onClick={() => setView("live")}
          >
            <span>实时面板</span>
            {meeting.state !== "idle" && <small>收听中</small>}
          </button>
        </nav>

        <div className="sidebar-footer">
          <div className="status-row">
            <span
              className={`status-dot ${
                meeting.state !== "idle" || micOn || systemAudioOn ? "on" : ""
              }`}
            />
            <span>
              {meeting.state === "listening"
                ? "会议收听中"
                : meeting.state === "paused"
                  ? "会议已暂停"
                  : systemAudioOn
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

        {settings &&
          modelStates.length > 0 &&
          !modelStates.some(
            (model) => model.id === settings.asrModel && model.ready,
          ) &&
          view !== "settings" && (
            <div className="banner warn global">
              <span>
                识别模型还没下载，开始会议前先下载（约{" "}
                {Math.round(
                  (modelStates.find((model) => model.id === settings.asrModel)
                    ?.totalBytes ?? 0) / 1_000_000,
                )}{" "}
                MB）。
              </span>
              <button onClick={() => setView("settings")}>去下载</button>
            </div>
          )}

        {meeting.state === "idle" &&
          !detectDismissed &&
          meetingApps.length > 0 && (
            <div className="banner ok global">
              <span>
                检测到「{meetingApps[0].name}」
                {micUsers.some((user) => user.pid === meetingApps[0].pid)
                  ? " 正在使用麦克风"
                  : " 正在运行"}
                ，要开始记录吗？
              </span>
              <button onClick={() => void startMeeting()}>开始记录</button>
              <button onClick={() => setDetectDismissed(true)}>不用</button>
            </div>
          )}

        {loading && !settings ? (
          <div className="loading">正在加载会译…</div>
        ) : view === "live" ? (
          <LiveView
            state={meeting.state}
            elapsed={meetingElapsed}
            micEnabled={meeting.micEnabled}
            lines={meetingLines}
            mode={settings?.meetingMode ?? "Online"}
            onModeChange={selectMeetingMode}
            notes={liveNotes}
            partials={partials}
            snapshots={snapshots}
            snapshotBusy={snapshotBusy}
            busy={meetingBusy}
            error={meetingError}
            onStart={() => void startMeeting()}
            onPause={() => void togglePauseMeeting()}
            onStop={() => void stopMeeting()}
            onToggleMic={() => void toggleMeetingMic()}
            onSnapshot={() => void captureSnapshot()}
            onDismissError={() => setMeetingError(null)}
          />
        ) : view === "records" ? (
          <RecordsView
            sessions={sessions}
            groups={groups}
            templates={templates}
            selectedId={selectedId}
            session={session}
            loading={loading}
            importing={importing}
            exportPath={exportPath}
            playback={playing}
            onSelect={(id) => void selectSession(id)}
            onRefresh={() => void refresh()}
            onReloadSession={() => {
              if (selectedId) void selectSession(selectedId);
            }}
            onCreateDemo={() => void createDemo()}
            onImport={() => void pickAndImport()}
            onCancelImport={cancelImport}
            onExport={(format) => void exportSession(format)}
            onReveal={revealExport}
            onPlayLine={(line) => void togglePlayLine(line)}
            onStopPlay={() => void stopPlayLine()}
            onError={(message) => setError(message)}
          />
        ) : view === "todos" ? (
          <TodoView
            onError={(message) => setError(message)}
            onMessage={setMessage}
            onOpenSession={(id) => {
              void selectSession(id);
              setView("records");
            }}
          />
        ) : settings ? (
          <SettingsView
            settings={settings}
            presets={presets}
            templates={templates}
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
            onDuplicateTemplate={(id) => void duplicateTemplate(id)}
            onDeleteTemplate={(id) => void removeTemplate(id)}
            onSaveTemplate={(template) => void saveTemplate(template)}
            glossary={glossary}
            onSaveGlossaryTerm={(term) => void saveGlossaryTerm(term)}
            onDeleteGlossaryTerm={(term) => void deleteGlossaryTerm(term)}
            devices={devices}
            micInfo={micInfo}
            previousInput={previousInput}
            onRefreshDevices={() => void refreshDevices()}
            onOpenVirtualMicDownload={openVirtualMicDownload}
            onRouteToVirtualMic={() => void routeToVirtualMic()}
            onRestoreInput={() => void restoreInput()}
            onToggleSpeak={(enabled) => void toggleSpeak(enabled)}
          />
        ) : null}

        {pttOn && (
          <div className="ptt-badge">同传收音中… 松开右 Option 结束</div>
        )}

        {message && (
          <div className="toast">
            <span>{message}</span>
            <button onClick={() => setMessage(null)}>×</button>
          </div>
        )}

        {dropActive && (
          <div className="drop-overlay">
            <div className="drop-card">
              <b>松手导入</b>
              <span>音频或视频会在本机识别，不上传</span>
            </div>
          </div>
        )}
      </main>
    </div>
  );
}
