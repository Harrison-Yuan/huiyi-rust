import { useEffect, useState } from "react";
import type { ReactNode } from "react";
import { listen } from "@tauri-apps/api/event";
import { api } from "./api";
import { ModelDownloadRow } from "./ModelDownloadRow";
import type {
  AiProvider,
  AppInfo,
  AppSettings,
  AudioDevices,
  DataDirStatus,
  GlossaryTerm,
  HotkeyStatus,
  MediaPermissionStatus,
  MicUsage,
  ModelFileStatus,
  ModelProgressPayload,
  NoteTemplate,
  PairingCode,
  ProviderPreset,
  SyncPreset,
  SyncSecretStatus,
  SyncSettings,
  SyncStatusInfo,
  SyncSummary,
  UpdateCheck,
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
  /** 模型下载由 App 层统一发起：切标签、切页面都不会打断进度。 */
  modelDownload: ModelProgressPayload | null;
  modelNotes: Record<string, string>;
  onDownloadModel: (model: string) => void;
  onDownloadModels: (models: string[]) => void;
  onCancelModelDownload: (model: string) => void;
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
  /** 自动保存状态：改动即保存，不再有保存按钮。 */
  saveState: "idle" | "saving" | "saved";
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

type SettingsTab = "general" | "notes" | "devices" | "about";

const SETTINGS_TABS: Array<{ id: SettingsTab; label: string }> = [
  { id: "general", label: "常规" },
  { id: "notes", label: "纪要" },
  { id: "devices", label: "设备与权限" },
  { id: "about", label: "关于" },
];

export function SettingsView(props: Props) {
  const { settings, providerDraft, presets } = props;
  const preset = presets.find((item) => item.id === providerDraft?.preset);
  const modelOptions =
    props.models.length > 0 ? props.models : (preset?.models ?? []);
  // 日常项、低频项分开，避免四十个开关一次铺在眼前。
  const [tab, setTab] = useState<SettingsTab>("general");

  // 离开「设备与权限」就停掉试听：看不到电平却还在采集，会让人以为设置没生效。
  useEffect(() => {
    if (tab === "devices") return;
    if (props.micOn) props.onToggleMic();
    if (props.systemAudioOn) props.onToggleSystemAudio();
  }, [tab, props.micOn, props.systemAudioOn, props.onToggleMic, props.onToggleSystemAudio]);

  return (
    <div className="settings">
      <header className="page-head">
        <div>
          <h1>设置</h1>
          <p className="muted">
            改动会自动保存到本机；密钥只写入 macOS Keychain。
          </p>
        </div>
        <span className={`save-state ${props.saveState}`}>
          {props.saveState === "saving"
            ? "正在保存…"
            : props.saveState === "saved"
              ? "已保存"
              : "自动保存"}
        </span>
      </header>

      <nav className="settings-tabs" role="tablist" aria-label="设置分类">
        {SETTINGS_TABS.map((item) => (
          <button
            key={item.id}
            role="tab"
            aria-selected={tab === item.id}
            className={`settings-tab ${tab === item.id ? "active" : ""}`}
            onClick={() => setTab(item.id)}
          >
            {item.label}
          </button>
        ))}
      </nav>

      {props.error && <div className="banner error">{props.error}</div>}
      {props.message && <div className="banner ok">{props.message}</div>}

      <div className="settings-grid">
        {tab === "general" && (
        <>
        <section className="card">
          <h2>翻译</h2>
          <p className="muted">
            字幕翻译与同声传译的开关、语言都在实时面板里随时可改；这里只决定用哪个翻译服务。
          </p>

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

          <p className="hint">
            免费机翻不用配置；配置了 AI 服务时，整句翻译会优先用 AI。
          </p>
        </section>

        <section className="card">
          <h2>会议与识别</h2>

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
            label="线下多人会议"
            hint="大家共用一支麦克风时打开：只靠麦克风、按声音区分发言人；线上会议请关闭。这个开关在实时面板开会前也能直接切换。"
            checked={settings.meetingMode === "Room"}
            onChange={(value) =>
              props.onChange({ meetingMode: value ? "Room" : "Online" })
            }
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
        </section>

        <LocalModelsCard
          settings={settings}
          onChange={props.onChange}
          modelDownload={props.modelDownload}
          modelNotes={props.modelNotes}
          onDownloadModel={props.onDownloadModel}
          onDownloadModels={props.onDownloadModels}
          onCancelModelDownload={props.onCancelModelDownload}
        />
        </>
        )}

        {tab === "general" && (
          <section className="card">
            <h2>启动</h2>
            <LaunchAtLoginRow settings={settings} onChange={props.onChange} />
          </section>
        )}
        {tab === "general" && (
          <SubtitleCard settings={settings} onChange={props.onChange} />
        )}

        {tab === "general" && <StorageCard />}

        {tab === "devices" && (
          <HotkeyCard platform={props.info?.platform ?? ""} />
        )}

        {tab === "devices" && (
          <PermissionCard platform={props.info?.platform ?? ""} />
        )}

        {tab === "notes" && (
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

          <Toggle
            label="会中实时整理纪要"
            hint="开会时约 45 秒用 AI 更新一次纪要，会多消耗 token；关掉则只在会议结束时生成。"
            checked={settings.liveNotes}
            onChange={(value) => props.onChange({ liveNotes: value })}
          />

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
        )}

        {tab === "general" && (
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
        )}

        {tab === "notes" && (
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
        )}

        {tab === "devices" && (
          <InputCheckCard
            micOn={props.micOn}
            micLevel={props.micLevel}
            micError={props.micError}
            onToggleMic={props.onToggleMic}
            systemAudioOn={props.systemAudioOn}
            systemAudioLevel={props.systemAudioLevel}
            systemAudioError={props.systemAudioError}
            onToggleSystemAudio={props.onToggleSystemAudio}
          />
        )}

        {tab === "devices" && (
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
            <>
              <p className="hint">
                安装 BlackHole 2ch 后，会议软件才能听到同传译文。
              </p>
              <ol className="guide-list">
                <li>点「打开 BlackHole 下载页」，下载 BlackHole 2ch 的 .pkg</li>
                <li>双击安装包，安装器会要求输入管理员密码（需要管理员账号）</li>
                <li>装完回到这里点「重新检测」，再点「切换默认输入」</li>
                <li>在会议软件里把麦克风选成 BlackHole 2ch</li>
              </ol>
            </>
          )}
          {props.micInfo?.installed && !props.micInfo.switchTool && (
            <p className="hint">
              想一键切换默认输入，需要先安装
              SwitchAudioSource；也可以到「系统设置 → 声音」手动切换。
            </p>
          )}
        </section>
        )}

        {tab === "about" && (
          <section className="card">
            <VoiceCloneCard />
          </section>
        )}

        {tab === "about" && (
          <section className="card">
            <UpdateCard version={props.info?.version ?? null} />
          </section>
        )}

        {tab === "about" && (
          <section className="card">
            <h2>关于</h2>
            <dl className="info-list">
              <dt>平台</dt>
              <dd>{props.info?.platform ?? "—"}</dd>
              <dt>内核版本</dt>
              <dd>{props.info?.version ?? "—"}</dd>
              <dt>模型目录</dt>
              <dd className="mono">{props.info?.modelsDir ?? "—"}</dd>
              <dt>系统音频</dt>
              <dd>{props.info?.systemAudio ?? "—"}</dd>
            </dl>
            <button className="ghost" onClick={props.onOpenDataDir}>
              打开数据目录
            </button>
          </section>
        )}
      </div>
    </div>
  );
}

function PairingCard() {
  const [includeSync, setIncludeSync] = useState(true);
  const [includeAi, setIncludeAi] = useState(true);
  const [pinInput, setPinInput] = useState("");
  const [generated, setGenerated] = useState<PairingCode | null>(null);
  const [importCode, setImportCode] = useState("");
  const [importPin, setImportPin] = useState("");
  const [busy, setBusy] = useState<string | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const generate = async () => {
    setBusy("正在生成配对码…");
    setError(null);
    setMessage(null);
    try {
      const code = await api.pairingCodes(
        includeSync,
        includeAi,
        pinInput.trim() || null,
      );
      setGenerated(code);
      setMessage("配对码已生成：另一台设备粘贴下面的内容并输入同一个口令");
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(null);
    }
  };

  const copyCode = async () => {
    if (!generated) return;
    try {
      await navigator.clipboard.writeText(generated.code);
      setMessage("配对码已复制");
    } catch {
      setError("复制失败，请手动选中配对码");
    }
  };

  const runImport = async () => {
    setBusy("正在导入配置…");
    setError(null);
    setMessage(null);
    try {
      const applied = await api.pairingImport(importCode, importPin);
      const parts: string[] = [];
      if (applied.syncApplied) parts.push("云同步");
      if (applied.aiApplied) parts.push("AI 服务");
      setMessage(`已导入：${parts.join("、")}`);
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(null);
    }
  };

  return (
    <>
      <div className="card-head">
        <h2>跨设备配对</h2>
        <span className="pill">本地加密 · 不经服务器</span>
      </div>
      <p className="muted">
        把云同步与 AI
        服务的设置打包成一段口令保护的配对码，在另一台设备粘贴或扫码导入。
        密钥只随配对码加密传输，不会明文落盘。
      </p>

      <Toggle
        label="包含云同步设置"
        hint="地址、账号与密钥会一起打包（未填完整时自动跳过）。"
        checked={includeSync}
        onChange={setIncludeSync}
      />
      <Toggle
        label="包含 AI 服务"
        hint="当前 AI 服务的地址、模型与密钥；没有密钥的自建服务也可以不带密钥导出。"
        checked={includeAi}
        onChange={setIncludeAi}
      />

      <Field label="配对口令">
        <input
          value={pinInput}
          onChange={(event) => setPinInput(event.target.value)}
          placeholder="至少 4 位；留空自动生成 6 位数字"
          spellCheck={false}
        />
      </Field>
      <div className="button-row">
        <button
          className="primary"
          onClick={() => void generate()}
          disabled={!!busy || (!includeSync && !includeAi)}
        >
          生成配对码
        </button>
      </div>

      {generated && (
        <>
          <p className="hint">
            口令：<b>{generated.pin}</b>
            ；另一台设备导入时要输入同一个口令。
          </p>
          <div
            className="pairing-qr"
            // 二维码 SVG 由后端生成，只包含配对码文本。
            dangerouslySetInnerHTML={{ __html: generated.qrSvg }}
          />
          <textarea
            className="pairing-code"
            readOnly
            value={generated.code}
            onFocus={(event) => event.target.select()}
          />
          <div className="button-row">
            <button className="ghost" onClick={() => void copyCode()}>
              复制配对码
            </button>
          </div>
        </>
      )}

      <Field label="粘贴配对码">
        <textarea
          className="pairing-code"
          value={importCode}
          onChange={(event) => setImportCode(event.target.value)}
          placeholder="粘贴以 HYP1: 开头的配对码"
          spellCheck={false}
        />
      </Field>
      <Field label="导入口令">
        <input
          type="password"
          value={importPin}
          onChange={(event) => setImportPin(event.target.value)}
          placeholder="另一台设备生成配对码时的口令"
          spellCheck={false}
        />
      </Field>
      <div className="button-row">
        <button
          className="primary"
          onClick={() => void runImport()}
          disabled={!!busy || !importCode.trim() || importPin.trim().length < 4}
        >
          导入配置
        </button>
      </div>

      {busy && <p className="hint">{busy}</p>}
      {message && <p className="hint">{message}</p>}
      {error && <p className="error-text">{error}</p>}
    </>
  );
}

function syncSummaryText(summary: SyncSummary): string {
  if (summary.skippedNotModified) return "远端没有变化，已跳过";
  const parts: string[] = [];
  if (summary.uploadedSessions)
    parts.push(`上传 ${summary.uploadedSessions} 场`);
  if (summary.downloadedSessions)
    parts.push(`下载 ${summary.downloadedSessions} 场`);
  if (summary.deletedSessions) parts.push(`删除 ${summary.deletedSessions} 场`);
  if (summary.updatedMetadata) parts.push("词库/模板/分组已更新");
  return parts.length > 0 ? parts.join("，") : "没有需要同步的内容";
}

function SyncCard() {
  const [presets, setPresets] = useState<SyncPreset[]>([]);
  const [settings, setSettings] = useState<SyncSettings | null>(null);
  const [secrets, setSecrets] = useState<SyncSecretStatus | null>(null);
  const [status, setStatus] = useState<SyncStatusInfo | null>(null);
  const [passwordInput, setPasswordInput] = useState("");
  const [passphraseInput, setPassphraseInput] = useState("");
  const [busy, setBusy] = useState<string | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let alive = true;
    Promise.all([
      api.syncPresets(),
      api.loadSyncSettings(),
      api.syncSecretStatus(),
      api.cloudSyncStatus(),
    ])
      .then(([presetList, syncSettings, secretStatus, syncStatus]) => {
        if (!alive) return;
        setPresets(presetList);
        setSettings(syncSettings);
        setSecrets(secretStatus);
        setStatus(syncStatus);
      })
      .catch((reason) => {
        if (alive) setError(String(reason));
      });
    return () => {
      alive = false;
    };
  }, []);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    listen<SyncStatusInfo>("sync-status", (event) => {
      setStatus(event.payload);
    })
      .then((stop) => {
        unlisten = stop;
      })
      .catch(() => undefined);
    return () => {
      unlisten?.();
    };
  }, []);

  if (!settings) {
    return (
      <>
        <h2>云同步</h2>
        <p className="muted">正在读取同步设置…</p>
        {error && <p className="error-text">{error}</p>}
      </>
    );
  }

  const preset = presets.find((item) => item.id === settings.preset);
  const isS3 = preset?.kind === "S3";
  const running = status?.running ?? false;

  const saveSettings = async (next: SyncSettings) => {
    setBusy("正在保存同步设置…");
    setError(null);
    try {
      const saved = await api.saveSyncSettings(next);
      setSettings(saved);
      setMessage("同步设置已保存");
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(null);
    }
  };

  const saveSecret = async (kind: "password" | "passphrase") => {
    const value = kind === "password" ? passwordInput : passphraseInput;
    if (!value.trim()) return;
    setBusy("正在保存密钥…");
    setError(null);
    try {
      await api.saveSyncSecret(kind, value.trim());
      setSecrets(await api.syncSecretStatus());
      if (kind === "password") setPasswordInput("");
      else setPassphraseInput("");
      setMessage("密钥已保存到 Keychain");
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(null);
    }
  };

  const deleteSecret = async (kind: "password" | "passphrase") => {
    setBusy("正在删除密钥…");
    setError(null);
    try {
      await api.deleteSyncSecret(kind);
      setSecrets(await api.syncSecretStatus());
      setMessage("已删除保存的密钥");
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(null);
    }
  };

  const testConnection = async () => {
    setBusy("正在连接远端…");
    setError(null);
    setMessage(null);
    try {
      await api.testSyncConnection(settings);
      setMessage("连接成功");
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(null);
    }
  };

  const syncNow = async () => {
    setBusy("正在同步…");
    setError(null);
    setMessage(null);
    try {
      const summary = await api.syncNow();
      setMessage(`同步完成：${syncSummaryText(summary)}`);
      setStatus(await api.cloudSyncStatus());
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(null);
    }
  };

  return (
    <>
      <div className="card-head">
        <h2>云同步</h2>
        <span className={`pill ${settings.enabled ? "green" : ""}`}>
          {settings.enabled ? (running ? "同步中" : "已开启") : "未开启"}
        </span>
      </div>
      <p className="muted">
        把已结束的会议、词库、模板与分组同步到自己的 WebDAV
        或对象存储；录音、密钥和日志从不上传。
      </p>

      <Toggle
        label="开启云同步"
        hint="会议结束后自动同步一次；也可以随时点「立即同步」。"
        checked={settings.enabled}
        onChange={(value) => setSettings({ ...settings, enabled: value })}
      />

      <Field label="平台">
        <select
          value={settings.preset}
          onChange={(event) => {
            const next = presets.find((item) => item.id === event.target.value);
            if (!next) return;
            setSettings({
              ...settings,
              preset: next.id,
              serverUrl: next.defaultEndpoint || settings.serverUrl,
              region: next.defaultRegion,
              pathStyle: next.defaultPathStyle,
            });
          }}
        >
          {presets.map((item) => (
            <option key={item.id} value={item.id}>
              {item.name}
            </option>
          ))}
        </select>
      </Field>

      <Field label={isS3 ? "Endpoint" : "WebDAV 地址"}>
        <input
          value={settings.serverUrl}
          onChange={(event) =>
            setSettings({ ...settings, serverUrl: event.target.value })
          }
          placeholder={
            isS3
              ? "https://oss-cn-hangzhou.aliyuncs.com"
              : "https://dav.example.com/dav"
          }
          spellCheck={false}
        />
      </Field>

      <Field label="远端目录">
        <input
          value={settings.remoteFolder}
          onChange={(event) =>
            setSettings({ ...settings, remoteFolder: event.target.value })
          }
          placeholder="HuiYiSync"
          spellCheck={false}
        />
      </Field>

      {isS3 && (
        <>
          <Field label="Bucket">
            <input
              value={settings.bucket}
              onChange={(event) =>
                setSettings({ ...settings, bucket: event.target.value })
              }
              placeholder="my-bucket"
              spellCheck={false}
            />
          </Field>
          <Field label="区域">
            <input
              value={settings.region}
              onChange={(event) =>
                setSettings({ ...settings, region: event.target.value })
              }
              placeholder="留空按 Endpoint 自动推断"
              spellCheck={false}
            />
          </Field>
          <Toggle
            label="使用 path-style 地址"
            hint="MinIO、Cloudflare R2 常用；OSS / COS 一般用虚拟主机风格。"
            checked={settings.pathStyle}
            onChange={(value) => setSettings({ ...settings, pathStyle: value })}
          />
        </>
      )}

      <Field label={isS3 ? "Access Key ID" : "用户名"}>
        <input
          value={settings.username}
          onChange={(event) =>
            setSettings({ ...settings, username: event.target.value })
          }
          placeholder={isS3 ? "Access Key" : "邮箱或账号"}
          spellCheck={false}
        />
      </Field>

      <Field label={isS3 ? "Secret Access Key" : "密码 / 应用密码"}>
        <input
          type="password"
          value={passwordInput}
          onChange={(event) => setPasswordInput(event.target.value)}
          placeholder={
            secrets?.password ? "已保存，输入新密钥可替换" : "粘贴密钥"
          }
          spellCheck={false}
        />
      </Field>
      <div className="button-row">
        <button
          className="ghost"
          onClick={() => void saveSecret("password")}
          disabled={!!busy || !passwordInput.trim()}
        >
          保存密钥
        </button>
        <button
          className="ghost"
          onClick={() => void deleteSecret("password")}
          disabled={!!busy || !secrets?.password}
        >
          删除密钥
        </button>
      </div>

      <Toggle
        label="端到端加密"
        hint="同步内容先压缩再用 AES-256-GCM 加密；口令只存 Keychain，换设备要填同一个口令。"
        checked={settings.encryptEnabled}
        onChange={(value) =>
          setSettings({ ...settings, encryptEnabled: value })
        }
      />
      {settings.encryptEnabled && (
        <>
          <Field label="同步口令">
            <input
              type="password"
              value={passphraseInput}
              onChange={(event) => setPassphraseInput(event.target.value)}
              placeholder={
                secrets?.passphrase
                  ? "已保存，输入新口令可替换"
                  : "设置一个同步口令"
              }
              spellCheck={false}
            />
          </Field>
          <div className="button-row">
            <button
              className="ghost"
              onClick={() => void saveSecret("passphrase")}
              disabled={!!busy || !passphraseInput.trim()}
            >
              保存口令
            </button>
            <button
              className="ghost"
              onClick={() => void deleteSecret("passphrase")}
              disabled={!!busy || !secrets?.passphrase}
            >
              删除口令
            </button>
          </div>
        </>
      )}

      <Toggle
        label="自动同步"
        hint="会议结束后在后台同步一次。"
        checked={settings.autoSync}
        onChange={(value) => setSettings({ ...settings, autoSync: value })}
      />

      <div className="button-row">
        <button
          className="primary"
          onClick={() => void saveSettings(settings)}
          disabled={!!busy}
        >
          保存设置
        </button>
        <button
          className="ghost"
          onClick={() => void testConnection()}
          disabled={!!busy || running}
        >
          测试连接
        </button>
        <button
          className="ghost"
          onClick={() => void syncNow()}
          disabled={!!busy || running || !settings.enabled}
        >
          立即同步
        </button>
      </div>

      <dl className="info-list">
        <dt>上次同步</dt>
        <dd>
          {status?.lastSyncAt
            ? formatSyncTime(status.lastSyncAt)
            : "还没有同步过"}
        </dd>
        <dt>最近结果</dt>
        <dd>
          {status?.lastError
            ? status.lastError
            : status?.lastSummary
              ? syncSummaryText(status.lastSummary)
              : "—"}
        </dd>
      </dl>

      {busy && <p className="hint">{busy}</p>}
      {message && <p className="hint">{message}</p>}
      {error && <p className="error-text">{error}</p>}
    </>
  );
}

function formatSyncTime(value: string): string {
  const time = new Date(value);
  if (Number.isNaN(time.getTime())) return value;
  return time.toLocaleString();
}

function LaunchAtLoginRow({
  settings,
  onChange,
}: {
  settings: AppSettings;
  onChange: (patch: Partial<AppSettings>) => void;
}) {
  const [error, setError] = useState<string | null>(null);

  const apply = async (enabled: boolean) => {
    setError(null);
    try {
      const actual = await api.setLaunchAtLogin(enabled);
      onChange({ launchAtLogin: actual });
    } catch (reason) {
      setError(String(reason));
    }
  };

  return (
    <>
      <Toggle
        label="登录时启动"
        hint="注册成系统登录项（SMAppService），随时能在「系统设置 → 通用 → 登录项」里关掉。"
        checked={settings.launchAtLogin}
        onChange={(value) => void apply(value)}
      />
      {error && <p className="error-text">{error}</p>}
    </>
  );
}

function SubtitleCard({
  settings,
  onChange,
}: {
  settings: AppSettings;
  onChange: (patch: Partial<AppSettings>) => void;
}) {
  const [visible, setVisible] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    api
      .subtitleVisible()
      .then(setVisible)
      .catch(() => {});
  }, []);

  const toggleVisible = async () => {
    setError(null);
    try {
      if (visible) {
        await api.subtitleHide();
        setVisible(false);
      } else {
        await api.subtitleShow();
        setVisible(true);
      }
    } catch (reason) {
      setError(String(reason));
    }
  };

  const toggleCaptures = async (hidden: boolean) => {
    onChange({ hideFromCaptures: hidden });
    setError(null);
    setMessage(null);
    try {
      await api.setHideFromCaptures(hidden);
      setMessage(
        hidden ? "字幕窗不会再出现在屏幕共享里" : "字幕窗会出现在屏幕共享里",
      );
    } catch (reason) {
      setError(String(reason));
    }
  };

  return (
    <section className="card">
      <div className="card-head">
        <h2>悬浮字幕</h2>
        <span className="pill">点击穿透 · 不抢焦点</span>
      </div>
      <p className="muted">
        字幕是一个独立的透明小窗，浮在所有 Space
        与全屏应用上方；点到它不会把键盘焦点从会议软件抢走。
      </p>

      <Toggle
        label="会议时显示悬浮字幕"
        hint="开会时自动弹出字幕窗；也可以在菜单栏图标里手动显示/隐藏。"
        checked={settings.display === "Subtitles"}
        onChange={(value) =>
          onChange({ display: value ? "Subtitles" : "Notes" })
        }
      />

      <Field label="字幕字号">
        <input
          type="range"
          min={16}
          max={56}
          step={1}
          value={settings.subtitleFontSize}
          onChange={(event) =>
            onChange({ subtitleFontSize: Number(event.target.value) })
          }
        />
        <p className="hint">{Math.round(settings.subtitleFontSize)} px</p>
      </Field>

      <Field label="背景不透明度">
        <input
          type="range"
          min={0.2}
          max={1}
          step={0.05}
          value={settings.overlayOpacity}
          onChange={(event) =>
            onChange({ overlayOpacity: Number(event.target.value) })
          }
        />
        <p className="hint">{Math.round(settings.overlayOpacity * 100)}%</p>
      </Field>

      <Toggle
        label="在屏幕共享中隐藏字幕"
        hint="打开后字幕窗不会被 Zoom / 腾讯会议 / 录屏软件拍到。"
        checked={settings.hideFromCaptures}
        onChange={(value) => void toggleCaptures(value)}
      />

      <div className="button-row">
        <button className="ghost" onClick={() => void toggleVisible()}>
          {visible ? "隐藏字幕窗" : "显示字幕窗"}
        </button>
      </div>

      {message && <p className="hint">{message}</p>}
      {error && <p className="error-text">{error}</p>}
    </section>
  );
}

const PANE_ACCESSIBILITY = "com.apple.preference.security?Privacy_Accessibility";
const PANE_INPUT_MONITORING = "com.apple.preference.security?Privacy_ListenEvent";

// 全局快捷键权限 + 麦克风占用；都是只读探测，点按钮才会跳转系统设置。
function HotkeyCard({ platform }: { platform: string }) {
  const [status, setStatus] = useState<HotkeyStatus | null>(null);
  const [mic, setMic] = useState<MicUsage | null>(null);
  const [error, setError] = useState<string | null>(null);
  // 辅助功能、输入监控、Carbon 兜底都是 macOS 的东西，其它平台只说明现状。
  const isMac = platform === "macOS";

  const refresh = async () => {
    setError(null);
    try {
      const [nextStatus, nextMic] = await Promise.all([
        api.hotkeyStatus(),
        api.micUsage(),
      ]);
      setStatus(nextStatus);
      setMic(nextMic);
    } catch (reason) {
      setError(String(reason));
    }
  };

  useEffect(() => {
    void refresh();
  }, []);

  const openPane = async (pane: string) => {
    setError(null);
    try {
      await api.openPrivacySettings(pane);
    } catch (reason) {
      setError(String(reason));
    }
  };

  const granted = (value: boolean | null) =>
    value === null ? "系统未提供" : value ? "已授权" : "未授权";

  const modeLabel =
    status?.mode === "tap"
      ? "右 Option 按住"
      : status?.mode === "carbon"
        ? `${status.combo}（Carbon 兜底）`
        : "未生效";

  const micLabel = !mic
    ? "检测中…"
    : mic.unknown
      ? "无法判断（CoreAudio 查询失败）"
      : !mic.capturing
        ? "空闲"
        : mic.users.length > 0
          ? `${mic.users.map((user) => user.name).join("、")} 正在使用`
          : "有程序在采集，但不是已知会议应用";

  return (
    <section className="card">
      <div className="card-head">
        <h2>全局快捷键与麦克风</h2>
        <span className="pill">{modeLabel}</span>
      </div>
      <p className="muted">
        {isMac
          ? "按住说话默认用右 Option，需要「辅助功能」授权；没授权时自动退回 Control+Option+Space 组合键（Carbon 注册，不需要额外权限，但会占用该组合键）。"
          : "当前平台还没有全局按住说话；窗口在前台时按住右 Alt 也能触发同传。"}
      </p>

      {isMac && (
        <>
          <div className="status-row">
            <span>辅助功能</span>
            <span className="pill">{granted(status?.permissions.accessibility ?? null)}</span>
          </div>
          <div className="status-row">
            <span>输入监控</span>
            <span className="pill">
              {granted(status?.permissions.inputMonitoring ?? null)}
            </span>
          </div>
        </>
      )}

      {status && status.guidance.length > 0 && (
        <ol className="guide-list">
          {status.guidance.map((step) => (
            <li key={step}>{step}</li>
          ))}
        </ol>
      )}

      <div className="button-row">
        {isMac && (
          <>
            <button className="ghost" onClick={() => void openPane(PANE_ACCESSIBILITY)}>
              打开辅助功能设置
            </button>
            <button
              className="ghost"
              onClick={() => void openPane(PANE_INPUT_MONITORING)}
            >
              打开输入监控设置
            </button>
          </>
        )}
        <button className="ghost" onClick={() => void refresh()}>
          重新检测
        </button>
      </div>

      <div className="status-row">
        <span>麦克风</span>
        <span className="pill">{micLabel}</span>
      </div>
      <p className="hint">
        {isMac
          ? "macOS 没有公开接口说明具体是哪个进程在采集，这里用「设备正在被采集 + 会议应用是 CoreAudio 客户端」推断，仅供参考。"
          : "当前平台还没有麦克风占用检测，这里只能显示未知。"}
      </p>
      {error && <p className="error-text">{error}</p>}
    </section>
  );
}

const MIC_LABELS: Record<string, string> = {
  authorized: "已授权",
  denied: "已拒绝",
  restricted: "受限",
  "not-determined": "未决定",
  unknown: "未知",
};

const PANE_MICROPHONE = "com.apple.preference.security?Privacy_Microphone";
const PANE_SCREEN_RECORDING = "com.apple.preference.security?Privacy_ScreenCapture";

// 采集权限：麦克风与屏幕录制，只查询不弹框；「请求授权」才会让系统弹一次。
function PermissionCard({ platform }: { platform: string }) {
  const [status, setStatus] = useState<MediaPermissionStatus | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  // 屏幕录制授权只存在于 macOS，其它平台不展示这一项。
  const isMac = platform === "macOS";

  const refresh = async () => {
    setError(null);
    try {
      setStatus(await api.mediaPermissions());
    } catch (reason) {
      setError(String(reason));
    }
  };

  useEffect(() => {
    void refresh();
  }, []);

  const openPane = async (pane: string) => {
    setError(null);
    try {
      await api.openPrivacySettings(pane);
    } catch (reason) {
      setError(String(reason));
    }
  };

  const requestScreen = async () => {
    setError(null);
    setMessage(null);
    try {
      const granted = await api.requestScreenPermission();
      setMessage(
        granted
          ? "屏幕录制已授权"
          : "请在弹出的系统提示里点「打开系统设置」，勾选会译后重启应用",
      );
      await refresh();
    } catch (reason) {
      setError(String(reason));
    }
  };

  // 打开一次采集流，系统才会把会译加进麦克风白名单并弹授权框。
  const requestMic = async () => {
    setError(null);
    setMessage(null);
    try {
      await api.startMic();
      await api.stopMic();
      setMessage(
        "已请求麦克风授权；如果没看到弹框，请到「系统设置 → 隐私与安全性 → 麦克风」里勾选会译",
      );
      await refresh();
    } catch (reason) {
      await refresh();
      setError(`麦克风没授权：${String(reason)}`);
    }
  };

  const micLabel = status ? (MIC_LABELS[status.microphone] ?? status.microphone) : "检测中…";
  const screenLabel = status
    ? status.screenRecording
      ? "已授权"
      : "未授权"
    : "检测中…";

  return (
    <section className="card">
      <div className="card-head">
        <h2>隐私权限</h2>
        <span className="pill">
          {isMac
            ? `麦克风 ${micLabel} · 屏幕录制 ${screenLabel}`
            : `麦克风 ${micLabel}`}
        </span>
      </div>
      <p className="muted">
        {isMac
          ? "麦克风用来听自己说话；电脑里的声音靠 ScreenCaptureKit 采集，需要「屏幕录制」授权。平时只查询状态，点下面的按钮才会向系统请求。"
          : "麦克风用来听自己说话；当前平台还没有系统声音采集。平时只查询状态，点下面的按钮才会向系统请求。"}
      </p>

      <div className="status-row">
        <span>麦克风</span>
        <span className="pill">{micLabel}</span>
      </div>
      {isMac && (
        <div className="status-row">
          <span>屏幕录制</span>
          <span className="pill">{screenLabel}</span>
        </div>
      )}

      {status && status.guidance.length > 0 && (
        <ol className="guide-list">
          {status.guidance.map((step) => (
            <li key={step}>{step}</li>
          ))}
        </ol>
      )}

      <div className="button-row">
        {status && status.microphone !== "authorized" && (
          <button className="primary" onClick={() => void requestMic()}>
            请求麦克风授权
          </button>
        )}
        {isMac && status && !status.screenRecording && (
          <button className="primary" onClick={() => void requestScreen()}>
            请求屏幕录制授权
          </button>
        )}
        <button className="ghost" onClick={() => void openPane(PANE_MICROPHONE)}>
          打开麦克风设置
        </button>
        {isMac && (
          <button
            className="ghost"
            onClick={() => void openPane(PANE_SCREEN_RECORDING)}
          >
            打开屏幕录制设置
          </button>
        )}
        <button className="ghost" onClick={() => void refresh()}>
          重新检测
        </button>
      </div>

      {message && <p className="hint">{message}</p>}
      {error && <p className="error-text">{error}</p>}
    </section>
  );
}

function UpdateCard({ version }: { version: string | null }) {
  const [checking, setChecking] = useState(false);
  const [result, setResult] = useState<UpdateCheck | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const check = async () => {
    setChecking(true);
    setError(null);
    setMessage(null);
    try {
      const found = await api.checkUpdates();
      setResult(found);
      if (!found.hasUpdate) setMessage(`已是最新版本 ${found.latest}`);
    } catch (reason) {
      setResult(null);
      setError(String(reason));
    } finally {
      setChecking(false);
    }
  };

  const openRelease = async () => {
    if (!result) return;
    try {
      await api.openReleasePage(result.url);
    } catch (reason) {
      setError(String(reason));
    }
  };

  return (
    <>
      <div className="card-head">
        <h2>版本更新</h2>
        <span className="pill">GitHub Releases</span>
      </div>
      <p className="muted">
        当前版本 {version ?? "—"}
        。检查只会读取发布说明，不会在后台下载或替换应用。
      </p>
      <div className="button-row">
        <button
          className="primary"
          onClick={() => void check()}
          disabled={checking}
        >
          {checking ? "正在检查…" : "检查更新"}
        </button>
        {result?.hasUpdate && (
          <button className="ghost" onClick={() => void openRelease()}>
            打开发布页
          </button>
        )}
      </div>

      {result?.hasUpdate && (
        <>
          <p className="muted">
            发现新版本 <strong>{result.latest}</strong>
          </p>
          {result.notes.length > 0 && (
            <ul className="update-notes">
              {result.notes.map((note) => (
                <li key={note}>{note}</li>
              ))}
            </ul>
          )}
        </>
      )}

      {message && <p className="hint">{message}</p>}
      {error && <p className="error-text">{error}</p>}
    </>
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

/// 输入检查：麦克风与电脑声音的电平，合并成一张卡，默认只放设备页。
function InputCheckCard({
  micOn,
  micLevel,
  micError,
  onToggleMic,
  systemAudioOn,
  systemAudioLevel,
  systemAudioError,
  onToggleSystemAudio,
}: {
  micOn: boolean;
  micLevel: number;
  micError: string | null;
  onToggleMic: () => void;
  systemAudioOn: boolean;
  systemAudioLevel: number;
  systemAudioError: string | null;
  onToggleSystemAudio: () => void;
}) {
  return (
    <section className="card">
      <div className="card-head">
        <h2>输入检查</h2>
        <span className="pill">只看电平 · 不保存</span>
      </div>
      <p className="muted">
        开始会议前想确认声音能不能进来时用；第一次读电脑声音需要在系统设置里允许「屏幕与系统录音」。
      </p>

      <div className="status-row">
        <span>麦克风</span>
        <span className="muted">{micOn ? "正在读取" : "未开始"}</span>
      </div>
      <div className={`level-track ${micOn ? "on" : ""}`}>
        <div
          className="level-fill"
          style={{ width: `${Math.round(micLevel * 100)}%` }}
        />
      </div>
      <div className="button-row">
        <button className={micOn ? "ghost" : "primary"} onClick={onToggleMic}>
          {micOn ? "停止麦克风" : "检查麦克风"}
        </button>
      </div>
      {micError && <p className="error-text">{micError}</p>}

      <div className="status-row">
        <span>电脑声音</span>
        <span className="muted">{systemAudioOn ? "正在读取" : "未开始"}</span>
      </div>
      <div className={`level-track ${systemAudioOn ? "on" : ""}`}>
        <div
          className="level-fill"
          style={{ width: `${Math.round(systemAudioLevel * 100)}%` }}
        />
      </div>
      <div className="button-row">
        <button
          className={systemAudioOn ? "ghost" : "primary"}
          onClick={onToggleSystemAudio}
        >
          {systemAudioOn ? "停止电脑声音" : "检查电脑声音"}
        </button>
      </div>
      {systemAudioError && <p className="error-text">{systemAudioError}</p>}
    </section>
  );
}

/// 本机识别相关的全部模型：识别权重、断句、声纹、会后分段。
function LocalModelsCard({
  settings,
  onChange,
  modelDownload,
  modelNotes,
  onDownloadModel,
  onDownloadModels,
  onCancelModelDownload,
}: {
  settings: AppSettings;
  onChange: (patch: Partial<AppSettings>) => void;
  modelDownload: ModelProgressPayload | null;
  modelNotes: Record<string, string>;
  onDownloadModel: (model: string) => void;
  onDownloadModels: (models: string[]) => void;
  onCancelModelDownload: (model: string) => void;
}) {
  const [statuses, setStatuses] = useState<ModelFileStatus[]>([]);

  const refresh = () => {
    api.modelStatus().then(setStatuses).catch(() => {});
  };

  useEffect(() => {
    void refresh();
    let disposed = false;
    let stop: (() => void) | null = null;
    listen("model-ready", () => void refresh())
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

  // 识别、断句、声纹、分段按顺序补齐；识别模型下载时本来就会带上断句与声纹。
  const ids = [settings.asrModel, "vad", "speaker", "diarization"];
  const statusOf = (id: string) => statuses.find((item) => item.id === id);
  const missing = ids.filter((id) => {
    const status = statusOf(id);
    return status && !status.ready;
  });
  const missingBytes = missing.reduce(
    (sum, id) => {
      const status = statusOf(id);
      return sum + Math.max(0, (status?.totalBytes ?? 0) - (status?.verifiedBytes ?? 0));
    },
    0,
  );
  const allReady =
    statuses.length > 0 && ids.every((id) => statusOf(id)?.ready === true);

  // 下载状态取 App 层的全局值：切标签、切页面都不会打断，回来还能看到进度。
  const row = (id: string) => (
    <ModelDownloadRow
      model={id}
      downloading={modelDownload?.model === id}
      progress={modelDownload?.model === id ? modelDownload : null}
      note={modelNotes[id] ?? null}
      onDownload={onDownloadModel}
      onCancel={onCancelModelDownload}
    />
  );

  return (
    <section className="card">
      <div className="card-head">
        <h2>本机模型</h2>
        {allReady ? (
          <span className="pill green">全部就绪</span>
        ) : modelDownload ? (
          <span className="pill">正在补齐…</span>
        ) : (
          <button
            className="ghost small"
            disabled={missing.length === 0}
            onClick={() => onDownloadModels(missing)}
          >
            {`一键补齐${missingBytes > 0 ? ` · 约 ${Math.round(missingBytes / 1_000_000)} MB` : ""}`}
          </button>
        )}
      </div>
      <p className="muted">
        识别在本机完成。断句与声纹模型随任一识别模型一起下载；会后整场分人的分段模型在第一次用到时自动下载。
      </p>

      <Field label="识别模型">
        <select
          value={settings.asrModel}
          onChange={(event) => onChange({ asrModel: event.target.value })}
        >
          <option value="sensevoice">
            SenseVoice（中/英/日/韩/粤，默认）
          </option>
          <option value="whisper-base">Whisper Base（多语轻量）</option>
          <option value="whisper-small">Whisper Small（多语高精度）</option>
        </select>
      </Field>

      {row(settings.asrModel)}

      <Toggle
        label="优先使用国内镜像下载模型"
        hint="打开时先走 hf-mirror，连不上再回落到 Hugging Face 与 GitHub；关掉则反过来。"
        checked={settings.chinaMirror}
        onChange={(value) => onChange({ chinaMirror: value })}
      />

      <div className="model-list">
        <h3>
          断句与声纹 <small>随识别模型补全</small>
        </h3>
        <div className="model-item">
          <b>Silero VAD（断句）</b>
          {row("vad")}
        </div>
        <div className="model-item">
          <b>CAM++（区分发言人）</b>
          {row("speaker")}
        </div>
      </div>

      <div className="model-list">
        <h3>
          会后整场分人 <small>按需下载</small>
        </h3>
        <div className="model-item">
          <b>pyannote 3.0（分段）</b>
          {row("diarization")}
        </div>
      </div>

      <p className="hint">
        模型不随安装包分发，下载后按固定大小与 SHA-256 校验，文件在数据目录的 models/
        下。断句或声纹缺失时，单独点一次下载即可补齐。
      </p>
    </section>
  );
}

/// 数据目录：默认在系统位置，也可以搬到别的磁盘；重启后生效。
function StorageCard() {
  const [status, setStatus] = useState<DataDirStatus | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const refresh = () => {
    api
      .dataDirStatus()
      .then(setStatus)
      .catch((reason) => setError(String(reason)));
  };

  useEffect(() => {
    void refresh();
  }, []);

  const choose = async () => {
    setError(null);
    setNote(null);
    let picked: string | null = null;
    try {
      picked = await api.pickDataFolder();
    } catch (reason) {
      setError(String(reason));
      return;
    }
    if (!picked) return;
    setBusy("正在复制数据…");
    try {
      setNote(await api.setDataDir(picked));
      await refresh();
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(null);
    }
  };

  const reset = async () => {
    setError(null);
    setNote(null);
    setBusy("正在恢复默认…");
    try {
      setNote(await api.setDataDir(null));
      await refresh();
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(null);
    }
  };

  const pending = status && status.configured !== status.current;

  return (
    <section className="card">
      <div className="card-head">
        <h2>数据与存储</h2>
        <span className="pill">{status?.custom ? "自定义目录" : "默认目录"}</span>
      </div>
      <p className="muted">
        设置、会议记录与识别模型都放在这个目录里。换目录会把现有数据复制过去，旧目录保留，可以自行删除。
      </p>

      <div className="status-row">
        <span>当前目录</span>
        <span className="mono">{status?.current ?? "读取中…"}</span>
      </div>
      {pending && (
        <div className="status-row">
          <span>重启后使用</span>
          <span className="mono">{status?.configured}</span>
        </div>
      )}

      <div className="button-row">
        <button className="ghost" disabled={!!busy} onClick={() => void choose()}>
          {busy ?? "更改目录…"}
        </button>
        {status?.custom && (
          <button className="ghost" disabled={!!busy} onClick={() => void reset()}>
            恢复默认
          </button>
        )}
      </div>

      <p className="hint">
        选择空文件夹或已有的会译数据目录；改完需要重启会译才生效。API Key
        存在系统钥匙串里，不受影响。
      </p>
      {note && <p className="hint">{note}</p>}
      {error && <p className="error-text">{error}</p>}

      {/* 普通用户不会配 WebDAV / S3，默认收起；需要的人点开就有完整能力。 */}
      <details className="advanced">
        <summary>
          <span>高级：云备份与跨设备迁移</span>
          <small>默认关闭，需要自备 WebDAV / S3 或另一台 Mac</small>
        </summary>
        <div className="advanced-body">
          <SyncCard />
          <PairingCard />
        </div>
      </details>
    </section>
  );
}
