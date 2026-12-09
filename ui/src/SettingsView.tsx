import { useEffect, useState } from "react";
import type { ReactNode } from "react";
import { api } from "./api";
import type {
  AiProvider,
  AppInfo,
  AppSettings,
  AudioDevices,
  GlossaryTerm,
  NoteTemplate,
  ProviderPreset,
  VirtualMicInfo,
  VoiceCloneKeyStatus,
  VoiceCloneProvider,
  VoiceCloneSettings,
} from "./types";

interface Props {
  settings: AppSettings;
  presets: ProviderPreset[];
  templates: NoteTemplate[];
  providerDraft: AiProvider | null;
  keyInput: string;
  hasKey: boolean;
  models: string[];
  busy: string | null;
  message: string | null;
  error: string | null;
  info: AppInfo | null;
  micOn: boolean;
  micLevel: number;
  micError: string | null;
  systemAudioOn: boolean;
  systemAudioLevel: number;
  systemAudioError: string | null;
  onChange: (patch: Partial<AppSettings>) => void;
  onSelectProvider: (provider: AiProvider) => void;
  onProviderChange: (patch: Partial<AiProvider>) => void;
  onPresetChange: (presetId: string) => void;
  onKeyInput: (value: string) => void;
  onSaveKey: () => void;
  onDeleteKey: () => void;
  onCheck: () => void;
  onFetchModels: () => void;
  onSave: () => void;
  onOpenDataDir: () => void;
  onToggleMic: () => void;
  onToggleSystemAudio: () => void;
  onNewProvider: () => void;
  onDuplicateTemplate: (id: string) => void;
  onDeleteTemplate: (id: string) => void;
  onSaveTemplate: (template: NoteTemplate) => void;
  glossary: GlossaryTerm[];
  onSaveGlossaryTerm: (term: GlossaryTerm) => void;
  onDeleteGlossaryTerm: (term: string) => void;
  devices: AudioDevices | null;
  micInfo: VirtualMicInfo | null;
  previousInput: string | null;
  onRefreshDevices: () => void;
  onOpenVirtualMicDownload: () => void;
  onRouteToVirtualMic: () => void;
  onRestoreInput: () => void;
  onToggleSpeak: (enabled: boolean) => void;
}

export function SettingsView(props: Props) {
  const { settings, providerDraft, presets } = props;
  const preset = presets.find((item) => item.id === providerDraft?.preset);
  const modelOptions =
    props.models.length > 0 ? props.models : (preset?.models ?? []);

  return (
    <div className="settings">
      <header className="page-head">
        <div>
          <h1>设置</h1>
          <p className="muted">设置保存在本机，密钥只写入 macOS Keychain。</p>
        </div>
        <div className="head-actions">
          <button
            className="primary"
            onClick={props.onSave}
            disabled={!!props.busy}
          >
            保存设置
          </button>
        </div>
      </header>

      {props.error && <div className="banner error">{props.error}</div>}
      {props.message && <div className="banner ok">{props.message}</div>}

      <div className="settings-grid">
        <section className="card">
          <h2>界面与收听</h2>

          <Field label="界面语言">
            <select
              value={settings.uiLanguage}
              onChange={(event) =>
                props.onChange({ uiLanguage: event.target.value })
              }
            >
              <option value="auto">跟随系统</option>
              <option value="zh-CN">简体中文</option>
              <option value="zh-TW">繁體中文</option>
              <option value="en">English</option>
              <option value="ja">日本語</option>
              <option value="ko">한국어</option>
            </select>
          </Field>

          <Field label="翻译成">
            <select
              value={settings.target}
              onChange={(event) =>
                props.onChange({ target: event.target.value })
              }
            >
              <option value="auto">跟随系统</option>
              <option value="zh-CN">简体中文</option>
              <option value="zh-TW">繁體中文</option>
              <option value="en">English</option>
              <option value="ja">日本語</option>
              <option value="ko">한국어</option>
              <option value="yue">粤语</option>
            </select>
          </Field>

          <Toggle
            label="翻译字幕"
            hint="关闭时只记录原文，不向翻译服务发送内容。"
            checked={settings.translationOn}
            onChange={(value) => props.onChange({ translationOn: value })}
          />

          <Field label="翻译源">
            <select
              value={settings.machineTranslator}
              onChange={(event) =>
                props.onChange({ machineTranslator: event.target.value })
              }
            >
              <option value="auto">自动（免费翻译轮流尝试）</option>
              <option value="ai">AI 大模型（更准，消耗额度）</option>
              <option value="transmart">腾讯交互翻译</option>
              <option value="volcengine">火山翻译</option>
              <option value="google">Google 翻译</option>
              <option value="yandex">Yandex 翻译</option>
              <option value="bing">必应翻译</option>
            </select>
          </Field>

          <Field label="发言人显示">
            <select
              value={settings.speakerDisplay}
              onChange={(event) =>
                props.onChange({
                  speakerDisplay: event.target
                    .value as AppSettings["speakerDisplay"],
                })
              }
            >
              <option value="Name">姓名（没名字时用编号）</option>
              <option value="NameWithNumber">姓名（发言人 1）</option>
              <option value="NumberOnly">仅编号</option>
            </select>
          </Field>

          <Toggle
            label="按声音区分发言人"
            hint="用声纹把不同的人标成发言人 1、2…；需要下载声纹模型。"
            checked={settings.speakerVoices}
            onChange={(value) => props.onChange({ speakerVoices: value })}
          />

          <Toggle
            label="自动纠正词库里的词"
            hint="识别时把常听错的名字、术语替换成词库里的标准写法。"
            checked={settings.glossaryOn}
            onChange={(value) => props.onChange({ glossaryOn: value })}
          />

          <Toggle
            label="同时听麦克风"
            hint="电脑声音和麦克风分开识别；会议室的讨论也会进入逐字稿。"
            checked={settings.listenMic}
            onChange={(value) => props.onChange({ listenMic: value })}
          />

          <Toggle
            label="保留本地录音"
            hint="开会时把两路声音写到本机，会后能点句回放；录音只留在这台电脑上。"
            checked={settings.keepAudio}
            onChange={(value) => props.onChange({ keepAudio: value })}
          />

          <Field label="录音保留天数">
            <input
              type="number"
              min={0}
              max={3650}
              value={settings.audioRetentionDays}
              onChange={(event) =>
                props.onChange({
                  audioRetentionDays: Number(event.target.value) || 0,
                })
              }
            />
            <p className="hint">
              0 表示一直保留；超过天数的录音在启动时自动删除。
            </p>
          </Field>

          <Field label="识别模型">
            <select
              value={settings.asrModel}
              onChange={(event) =>
                props.onChange({ asrModel: event.target.value })
              }
            >
              <option value="sensevoice">
                SenseVoice（中/英/日/韩/粤，默认）
              </option>
              <option value="whisper-base">Whisper Base（多语轻量）</option>
              <option value="whisper-small">Whisper Small（多语高精度）</option>
            </select>
          </Field>

          <Toggle
            label="优先使用国内镜像下载模型"
            hint="Hugging Face 下载失败时自动改用 hf-mirror。"
            checked={settings.chinaMirror}
            onChange={(value) => props.onChange({ chinaMirror: value })}
          />

          <Toggle
            label="登录时启动"
            hint="下一阶段接入 SMAppService 后生效。"
            checked={settings.launchAtLogin}
            onChange={(value) => props.onChange({ launchAtLogin: value })}
          />
        </section>

        <section className="card">
          <h2>纪要模板</h2>
          <Field label="默认模板">
            <select
              value={settings.defaultTemplateId}
              onChange={(event) =>
                props.onChange({ defaultTemplateId: event.target.value })
              }
            >
              {props.templates.map((template) => (
                <option key={template.id} value={template.id}>
                  {template.category} · {template.name}
                </option>
              ))}
            </select>
          </Field>
          <p className="hint">
            会议结束时按这个模板生成纪要；单场会议也可以在记录页里换模板。
          </p>

          <div className="template-list">
            {props.templates
              .filter((template) => !template.builtIn)
              .map((template) => (
                <TemplateRow
                  key={template.id}
                  template={template}
                  onSave={props.onSaveTemplate}
                  onDelete={props.onDeleteTemplate}
                />
              ))}
            {props.templates.every((template) => template.builtIn) && (
              <p className="muted">还没有自己的模板。复制一个内置模板再改。</p>
            )}
          </div>

          <div className="button-row">
            <button
              className="ghost"
              onClick={() =>
                props.onDuplicateTemplate(settings.defaultTemplateId)
              }
            >
              复制当前模板为我的
            </button>
          </div>
          <p className="hint">
            自己的模板只保存关注点和分区要求；内置模板始终可用。
          </p>
        </section>

        <section className="card">
          <h2>词库</h2>
          <p className="muted">
            把常听错的名字、公司名、术语加进来；识别时会自动替换成标准写法。
          </p>
          <GlossaryEditor
            glossary={props.glossary}
            onSave={props.onSaveGlossaryTerm}
            onDelete={props.onDeleteGlossaryTerm}
          />
        </section>

        <section className="card ai-card">
          <div className="card-head">
            <h2>AI 服务</h2>
            <span className={`pill ${props.hasKey ? "green" : ""}`}>
              {props.hasKey ? "密钥已在 Keychain" : "还没有密钥"}
            </span>
          </div>

          <div className="provider-row">
            {settings.providers.map((provider) => (
              <button
                key={provider.id}
                className={`provider-chip ${
                  provider.id === providerDraft?.id ? "selected" : ""
                }`}
                onClick={() => props.onSelectProvider(provider)}
              >
                {provider.name || provider.preset}
              </button>
            ))}
            <button className="provider-chip add" onClick={props.onNewProvider}>
              + 新建服务
            </button>
          </div>

          {providerDraft ? (
            <>
              <Field label="平台">
                <select
                  value={providerDraft.preset}
                  onChange={(event) => props.onPresetChange(event.target.value)}
                >
                  {presets.map((item) => (
                    <option key={item.id} value={item.id}>
                      {item.name}
                    </option>
                  ))}
                </select>
              </Field>

              <Field label="名称">
                <input
                  value={providerDraft.name}
                  onChange={(event) =>
                    props.onProviderChange({ name: event.target.value })
                  }
                  placeholder="显示在界面上的名字"
                />
              </Field>

              <Field label="Base URL">
                <input
                  value={providerDraft.baseUrl}
                  onChange={(event) =>
                    props.onProviderChange({ baseUrl: event.target.value })
                  }
                  placeholder={preset?.baseUrl || "https://example.com/v1"}
                  spellCheck={false}
                />
              </Field>

              <Field label="模型">
                <input
                  value={providerDraft.model}
                  onChange={(event) =>
                    props.onProviderChange({ model: event.target.value })
                  }
                  list="huiyi-models"
                  placeholder={modelOptions[0] ?? "模型名"}
                  spellCheck={false}
                />
                <datalist id="huiyi-models">
                  {modelOptions.map((model) => (
                    <option key={model} value={model} />
                  ))}
                </datalist>
              </Field>

              <Field label="API Key">
                <input
                  type="password"
                  value={props.keyInput}
                  onChange={(event) => props.onKeyInput(event.target.value)}
                  placeholder={
                    props.hasKey ? "已保存，输入新 key 可替换" : "粘贴 API Key"
                  }
                  spellCheck={false}
                />
              </Field>

              {preset?.hint && <p className="hint">{preset.hint}</p>}
              {preset?.keyUrl && (
                <p className="hint mono">获取密钥：{preset.keyUrl}</p>
              )}

              <div className="button-row">
                <button
                  className="primary"
                  onClick={props.onSaveKey}
                  disabled={!!props.busy}
                >
                  保存密钥
                </button>
                <button
                  className="ghost"
                  onClick={props.onDeleteKey}
                  disabled={!!props.busy || !props.hasKey}
                >
                  删除密钥
                </button>
                <button
                  className="ghost"
                  onClick={props.onCheck}
                  disabled={!!props.busy}
                >
                  检查连接
                </button>
                <button
                  className="ghost"
                  onClick={props.onFetchModels}
                  disabled={!!props.busy}
                >
                  获取模型列表
                </button>
              </div>
              {props.busy && <p className="hint">{props.busy}</p>}
            </>
          ) : (
            <p className="muted">还没有设置 AI 服务。</p>
          )}
        </section>

        <section className="card">
          <h2>系统声音测试</h2>
          <p className="muted">
            用 ScreenCaptureKit
            读取电脑正在播放的声音，只计算电平，不保存、不上传。第一次使用需要在系统设置里允许「屏幕与系统录音」。
          </p>
          <div className={`level-track ${props.systemAudioOn ? "on" : ""}`}>
            <div
              className="level-fill"
              style={{ width: `${Math.round(props.systemAudioLevel * 100)}%` }}
            />
          </div>
          <div className="button-row">
            <button
              className={props.systemAudioOn ? "ghost" : "primary"}
              onClick={props.onToggleSystemAudio}
            >
              {props.systemAudioOn ? "停止监听" : "开始监听"}
            </button>
            <span className="muted">
              {props.systemAudioOn ? "正在读取电脑声音" : "未开始"}
            </span>
          </div>
          {props.systemAudioError && (
            <p className="error-text">{props.systemAudioError}</p>
          )}
        </section>

        <section className="card">
          <h2>麦克风测试</h2>
          <p className="muted">
            只读取默认输入设备的电平，不保存、不上传。系统音频采集在下一阶段接入。
          </p>
          <div className={`level-track ${props.micOn ? "on" : ""}`}>
            <div
              className="level-fill"
              style={{ width: `${Math.round(props.micLevel * 100)}%` }}
            />
          </div>
          <div className="button-row">
            <button
              className={props.micOn ? "ghost" : "primary"}
              onClick={props.onToggleMic}
            >
              {props.micOn ? "停止监听" : "开始监听"}
            </button>
            <span className="muted">
              {props.micOn ? "正在读取麦克风" : "未开始"}
            </span>
          </div>
          {props.micError && <p className="error-text">{props.micError}</p>}
        </section>

        <section className="card">
          <h2>虚拟麦克风</h2>
          <p className="muted">
            同传时把译文送进会议软件需要一块虚拟声卡（BlackHole）。检测到后，译文会直接输出到这里，会议软件的麦克风选
            BlackHole 即可听到。
          </p>
          <dl className="info-list">
            <dt>安装状态</dt>
            <dd>{props.micInfo?.installed ? "已安装" : "未检测到"}</dd>
            <dt>虚拟麦克风</dt>
            <dd>{props.devices?.virtualMic ?? "未检测到"}</dd>
            <dt>默认输入</dt>
            <dd>{props.devices?.defaultInput ?? "—"}</dd>
            <dt>切换工具</dt>
            <dd>
              {props.micInfo?.switchTool
                ? "SwitchAudioSource 可用"
                : "未安装 SwitchAudioSource"}
            </dd>
            {props.micInfo?.driverPath && (
              <>
                <dt>驱动路径</dt>
                <dd className="mono">{props.micInfo.driverPath}</dd>
              </>
            )}
            {props.micInfo?.sha256 && (
              <>
                <dt>驱动 SHA-256</dt>
                <dd className="mono">{props.micInfo.sha256}</dd>
              </>
            )}
          </dl>

          <Toggle
            label="打开同声传译"
            hint="打开时把默认输入切到虚拟麦克风（会议软件用「默认」就能听到译文）；关闭或退出会译时自动切回原来的麦克风。"
            checked={settings.speakEnabled}
            onChange={props.onToggleSpeak}
          />

          <div className="button-row">
            <button className="ghost" onClick={props.onRefreshDevices}>
              重新检测
            </button>
            <button className="ghost" onClick={props.onOpenVirtualMicDownload}>
              打开 BlackHole 下载页
            </button>
            <button
              className="primary"
              onClick={props.onRouteToVirtualMic}
              disabled={
                !props.devices?.virtualMic || !props.micInfo?.switchTool
              }
            >
              切换默认输入
            </button>
            {props.previousInput && (
              <button className="ghost" onClick={props.onRestoreInput}>
                恢复到 {props.previousInput}
              </button>
            )}
          </div>

          {!props.micInfo?.installed && (
            <p className="hint">
              安装 BlackHole 2ch 后，会议软件才能听到同传译文。
            </p>
          )}
          {props.micInfo?.installed && !props.micInfo.switchTool && (
            <p className="hint">
              想一键切换默认输入，需要先安装
              SwitchAudioSource；也可以到「系统设置 → 声音」手动切换。
            </p>
          )}
        </section>

        <section className="card">
          <VoiceCloneCard />
        </section>

        <section className="card">
          <h2>状态</h2>
          <dl className="info-list">
            <dt>平台</dt>
            <dd>{props.info?.platform ?? "—"}</dd>
            <dt>内核版本</dt>
            <dd>{props.info?.version ?? "—"}</dd>
            <dt>数据目录</dt>
            <dd className="mono">{props.info?.dataDir ?? "—"}</dd>
            <dt>模型目录</dt>
            <dd className="mono">{props.info?.modelsDir ?? "—"}</dd>
            <dt>系统音频</dt>
            <dd>{props.info?.systemAudio ?? "—"}</dd>
          </dl>
          <button className="ghost" onClick={props.onOpenDataDir}>
            打开数据目录
          </button>
        </section>
      </div>
    </div>
  );
}

function VoiceCloneCard() {
  const [providers, setProviders] = useState<VoiceCloneProvider[]>([]);
  const [clone, setClone] = useState<VoiceCloneSettings | null>(null);
  const [keyStatus, setKeyStatus] = useState<VoiceCloneKeyStatus | null>(null);
  const [keyInput, setKeyInput] = useState("");
  const [sampleText, setSampleText] = useState("");
  const [voiceId, setVoiceId] = useState("");
  const [recording, setRecording] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let alive = true;
    Promise.all([
      api.voiceCloneProviders(),
      api.voiceCloneDefaultSampleText(),
      api.voiceCloneSettings(),
    ])
      .then(([list, text, settings]) => {
        if (!alive) return;
        setProviders(list);
        setSampleText(text);
        setClone(settings);
        setVoiceId(settings.voiceIds[settings.provider] ?? "");
      })
      .catch((reason) => {
        if (alive) setError(String(reason));
      });
    return () => {
      alive = false;
    };
  }, []);

  const providerId = clone?.provider;

  useEffect(() => {
    if (!providerId) return;
    let alive = true;
    api
      .voiceCloneKeyStatus(providerId)
      .then((status) => {
        if (alive) setKeyStatus(status);
      })
      .catch(() => {
        if (alive) setKeyStatus(null);
      });
    return () => {
      alive = false;
    };
  }, [providerId]);

  if (!clone) {
    return (
      <>
        <h2>我的声音</h2>
        <p className="muted">正在读取音色设置…</p>
        {error && <p className="error-text">{error}</p>}
      </>
    );
  }

  const provider = providers.find((item) => item.id === clone.provider);
  const keyText = keyStatus?.saved
    ? "已保存独立密钥"
    : keyStatus?.reusedFromAi
      ? "复用同平台 AI 服务的密钥"
      : "还没有密钥";

  const patch = (next: VoiceCloneSettings) => {
    setClone(next);
    setError(null);
    api
      .saveVoiceCloneSettings(next)
      .catch((reason) => setError(String(reason)));
  };

  const saveKey = async () => {
    const key = keyInput.trim();
    if (!key) return;
    setBusy("正在保存密钥…");
    setError(null);
    try {
      await api.saveVoiceCloneKey(clone.provider, key);
      setKeyInput("");
      setKeyStatus(await api.voiceCloneKeyStatus(clone.provider));
      setMessage("密钥已保存到 Keychain");
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(null);
    }
  };

  const deleteKey = async () => {
    setBusy("正在删除密钥…");
    setError(null);
    try {
      await api.deleteVoiceCloneKey(clone.provider);
      setKeyStatus(await api.voiceCloneKeyStatus(clone.provider));
      setMessage("已删除这个平台的独立密钥");
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(null);
    }
  };

  const enroll = async () => {
    if (!recording) {
      setError(null);
      setMessage(null);
      setBusy("正在打开麦克风…");
      try {
        await api.voiceSampleStart();
        setRecording(true);
        setMessage("正在录制参考朗读，读完后点「停止并复刻」。");
      } catch (reason) {
        setError(String(reason));
      } finally {
        setBusy(null);
      }
      return;
    }
    setBusy("正在上传并复刻音色…");
    setError(null);
    try {
      const sample = await api.voiceSampleStop();
      setRecording(false);
      if (!sample) {
        setMessage(null);
        return;
      }
      setMessage(`录到 ${sample.seconds.toFixed(1)} 秒，正在复刻…`);
      const id = await api.voiceCloneEnroll(
        clone.provider,
        sample.path,
        provider?.needsSampleText ? sampleText : null,
      );
      setClone({
        ...clone,
        enabled: true,
        voiceIds: { ...clone.voiceIds, [clone.provider]: id },
      });
      setVoiceId(id);
      setKeyStatus(await api.voiceCloneKeyStatus(clone.provider));
      setMessage(`复刻成功：${id}。点「试听我的声音」确认效果。`);
    } catch (reason) {
      setRecording(false);
      setError(String(reason));
    } finally {
      setBusy(null);
    }
  };

  const cancelRecord = async () => {
    await api.voiceSampleCancel().catch(() => undefined);
    setRecording(false);
    setMessage(null);
  };

  const preview = async () => {
    setBusy("正在合成试听…");
    setError(null);
    try {
      await api.previewCloneVoice(sampleText || null);
      setMessage("正在播放复刻音色");
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(null);
    }
  };

  return (
    <>
      <div className="card-head">
        <h2>我的声音</h2>
        <span
          className={`pill ${
            keyStatus?.saved || keyStatus?.reusedFromAi ? "green" : ""
          }`}
        >
          {keyText}
        </span>
      </div>
      <p className="muted">
        同传时用自己的声音朗读译文：录一段参考朗读上传到云端复刻音色。密钥只写入
        macOS Keychain，声音样本只留在这台电脑上。
      </p>

      <Toggle
        label="用我的声音朗读译文"
        hint="复刻成功后默认开启；云端合成失败时自动退回系统声音。"
        checked={clone.enabled}
        onChange={(value) => patch({ ...clone, enabled: value })}
      />

      <Field label="平台">
        <select
          value={clone.provider}
          onChange={(event) => {
            const id = event.target.value;
            setVoiceId(clone.voiceIds[id] ?? "");
            patch({ ...clone, provider: id });
          }}
        >
          {providers.map((item) => (
            <option key={item.id} value={item.id}>
              {item.name}
            </option>
          ))}
        </select>
      </Field>

      <Field label="模型">
        <select
          value={clone.models[clone.provider] ?? provider?.models[0] ?? ""}
          onChange={(event) =>
            patch({
              ...clone,
              models: { ...clone.models, [clone.provider]: event.target.value },
            })
          }
        >
          {(provider?.models ?? []).map((model) => (
            <option key={model} value={model}>
              {model}
            </option>
          ))}
        </select>
      </Field>

      {provider?.keyUrl && (
        <p className="hint mono">获取密钥：{provider.keyUrl}</p>
      )}

      <Field label="API Key">
        <input
          type="password"
          value={keyInput}
          onChange={(event) => setKeyInput(event.target.value)}
          placeholder={
            keyStatus?.saved
              ? "已保存，输入新 key 可替换"
              : "粘贴这个平台的 API Key"
          }
          spellCheck={false}
        />
      </Field>
      <div className="button-row">
        <button
          className="ghost"
          onClick={saveKey}
          disabled={!!busy || !keyInput.trim()}
        >
          保存密钥
        </button>
        <button
          className="ghost"
          onClick={deleteKey}
          disabled={!!busy || !keyStatus?.saved}
        >
          删除密钥
        </button>
      </div>

      <Field label="参考朗读文本">
        <textarea
          value={sampleText}
          onChange={(event) => setSampleText(event.target.value)}
          rows={3}
        />
      </Field>
      <p className="hint">
        安静环境下朗读 10~15 秒后点「停止并复刻」，会自动上传并填入音色 ID。
      </p>

      <Field label="音色 ID">
        <input
          value={voiceId}
          onChange={(event) => setVoiceId(event.target.value)}
          onBlur={() =>
            patch({
              ...clone,
              voiceIds: {
                ...clone.voiceIds,
                [clone.provider]: voiceId.trim(),
              },
            })
          }
          placeholder="复刻后自动填入，也可粘贴已有音色 ID"
          spellCheck={false}
        />
      </Field>

      <div className="button-row">
        <button
          className={recording ? "ghost" : "primary"}
          onClick={enroll}
          disabled={!!busy}
        >
          {recording ? "停止并复刻" : "录制复刻"}
        </button>
        {recording && (
          <button className="ghost" onClick={cancelRecord} disabled={!!busy}>
            取消录制
          </button>
        )}
        <button
          className="ghost"
          onClick={preview}
          disabled={!!busy || !voiceId.trim()}
        >
          试听我的声音
        </button>
      </div>

      {busy && <p className="hint">{busy}</p>}
      {message && <p className="hint">{message}</p>}
      {error && <p className="error-text">{error}</p>}
    </>
  );
}

function GlossaryEditor({
  glossary,
  onSave,
  onDelete,
}: {
  glossary: GlossaryTerm[];
  onSave: (term: GlossaryTerm) => void;
  onDelete: (term: string) => void;
}) {
  const [term, setTerm] = useState("");
  const [aliases, setAliases] = useState("");
  const [misheard, setMisheard] = useState("");

  const split = (value: string) =>
    value
      .split(/[,，、;；\s]+/)
      .map((item) => item.trim())
      .filter(Boolean);

  const add = () => {
    const name = term.trim();
    if (!name) return;
    const next: GlossaryTerm = {
      term: name,
      aliases: split(aliases),
      misheard: split(misheard),
    };
    onSave(next);
    setTerm("");
    setAliases("");
    setMisheard("");
  };

  return (
    <div className="glossary">
      <div className="glossary-form">
        <input
          value={term}
          onChange={(event) => setTerm(event.target.value)}
          placeholder="标准写法，例如 会译"
        />
        <input
          value={aliases}
          onChange={(event) => setAliases(event.target.value)}
          placeholder="别名，逗号分隔，例如 汇译、会意"
          spellCheck={false}
        />
        <input
          value={misheard}
          onChange={(event) => setMisheard(event.target.value)}
          placeholder="常听错成，逗号分隔"
          spellCheck={false}
          onKeyDown={(event) => {
            if (event.key === "Enter") add();
          }}
        />
        <button className="primary small" onClick={add} disabled={!term.trim()}>
          添加
        </button>
      </div>

      <div className="template-list">
        {glossary.map((item) => (
          <div key={item.term} className="template-row">
            <span className="template-name">{item.term}</span>
            <span className="muted">
              {[...item.aliases, ...item.misheard].join(" / ") || "—"}
            </span>
            <button className="ghost small" onClick={() => onDelete(item.term)}>
              删除
            </button>
          </div>
        ))}
        {glossary.length === 0 && (
          <p className="muted">还没有词条。把常听错的名字加进来试试。</p>
        )}
      </div>
    </div>
  );
}

function TemplateRow({
  template,
  onSave,
  onDelete,
}: {
  template: NoteTemplate;
  onSave: (template: NoteTemplate) => void;
  onDelete: (id: string) => void;
}) {
  const [editing, setEditing] = useState(false);
  const [name, setName] = useState(template.name);
  const [focus, setFocus] = useState(template.focus);

  if (!editing) {
    return (
      <div className="template-row">
        <span className="template-name">{template.name}</span>
        <span className="muted">{template.focus}</span>
        <button className="ghost small" onClick={() => setEditing(true)}>
          编辑
        </button>
        <button className="ghost small" onClick={() => onDelete(template.id)}>
          删除
        </button>
      </div>
    );
  }
  return (
    <div className="template-row editing">
      <input
        value={name}
        onChange={(event) => setName(event.target.value)}
        placeholder="模板名"
      />
      <textarea
        value={focus}
        onChange={(event) => setFocus(event.target.value)}
        rows={2}
        placeholder="写纪要时最关注什么"
      />
      <div className="button-row">
        <button
          className="primary small"
          onClick={() => {
            onSave({ ...template, name: name.trim() || template.name, focus });
            setEditing(false);
          }}
        >
          保存
        </button>
        <button className="ghost small" onClick={() => setEditing(false)}>
          取消
        </button>
      </div>
    </div>
  );
}

function Field({ label, children }: { label: string; children: ReactNode }) {
  return (
    <label className="field">
      <span>{label}</span>
      {children}
    </label>
  );
}

function Toggle({
  label,
  hint,
  checked,
  onChange,
}: {
  label: string;
  hint?: string;
  checked: boolean;
  onChange: (value: boolean) => void;
}) {
  return (
    <label className="toggle-row">
      <span>
        <b>{label}</b>
        {hint && <small>{hint}</small>}
      </span>
      <input
        type="checkbox"
        checked={checked}
        onChange={(event) => onChange(event.target.checked)}
      />
    </label>
  );
}
