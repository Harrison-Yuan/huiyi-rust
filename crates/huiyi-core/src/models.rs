//! 本地识别模型：清单、下载、SHA-256 校验。
//!
//! 模型不随安装包分发，首次使用时下载；每个文件按固定大小与 SHA-256 校验，
//! 校验通过后写一个同名 `.ok` 标记，下次启动不必重复计算哈希。
//! 参考实现：`huiyi/src/HuiYi.Core/Speech/ModelStore.cs`。

use crate::error::{CoreError, Result};
use crate::paths;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// 识别模型的种类；与 C# 版 `AsrModel` 一致。
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AsrModel {
    SenseVoice,
    WhisperBase,
    WhisperSmall,
}

impl AsrModel {
    pub const ALL: [AsrModel; 3] = [
        AsrModel::SenseVoice,
        AsrModel::WhisperBase,
        AsrModel::WhisperSmall,
    ];

    /// 解析用户输入或设置里的模型 id；无法识别时回到 SenseVoice。
    pub fn parse(id: &str) -> Self {
        match id.trim().to_lowercase().as_str() {
            "whisper-base" | "whisper_base" | "whisperbase" => AsrModel::WhisperBase,
            "whisper-small" | "whisper_small" | "whispersmall" => AsrModel::WhisperSmall,
            _ => AsrModel::SenseVoice,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            AsrModel::SenseVoice => "sensevoice",
            AsrModel::WhisperBase => "whisper-base",
            AsrModel::WhisperSmall => "whisper-small",
        }
    }

    pub fn is_whisper(self) -> bool {
        matches!(self, AsrModel::WhisperBase | AsrModel::WhisperSmall)
    }

    /// 界面上的名字。
    pub fn display_name(self) -> &'static str {
        match self {
            AsrModel::SenseVoice => "SenseVoice（默认）",
            AsrModel::WhisperBase => "Whisper Base（多语轻量）",
            AsrModel::WhisperSmall => "Whisper Small（多语高精度）",
        }
    }
}

/// 同一个模型的某个已发布版本；上游重新导出时大小和哈希会变，但权重相同。
#[derive(Clone, Copy, Debug)]
pub struct ModelVersion {
    pub size: u64,
    pub sha256: &'static str,
}

/// 一个需要落在本地的模型文件。
#[derive(Clone, Copy, Debug)]
pub struct ModelFile {
    /// 相对模型根目录的路径，固定用 `/` 分隔。
    pub relative_path: &'static str,
    /// 候选下载地址，第一个是官方源，其余是回退（如国内镜像）。
    pub urls: &'static [&'static str],
    /// 可接受的版本，第一个是当前发布的版本。
    pub versions: &'static [ModelVersion],
}

impl ModelFile {
    /// 当前发布版本的文件大小。
    pub fn size(&self) -> u64 {
        self.versions[0].size
    }

    /// 已接受版本里最大的那个；断点续传时用它判断 `.part` 还可能是某个版本的前缀。
    pub fn max_size(&self) -> u64 {
        self.versions
            .iter()
            .map(|version| version.size)
            .max()
            .unwrap_or(0)
    }

    pub fn fits(&self, length: u64) -> bool {
        self.versions.iter().any(|version| version.size == length)
    }

    pub fn matches(&self, length: u64, sha256: &str) -> bool {
        let sha256 = sha256.trim().to_ascii_lowercase();
        self.versions
            .iter()
            .any(|version| version.size == length && version.sha256 == sha256)
    }
}

const VAD_FILE: &str = "silero_vad.onnx";
const SPEAKER_FILE: &str = "3dspeaker_speech_campplus_sv_zh-cn_16k-common.onnx";
/// 连不上就换下一个源；读流卡住同样要断，否则界面会一直停在 0% 不动。
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// 一次 Range 请求的下载窗口；小窗口让「卡住」只损失几 MB，而不是整个文件。
const WINDOW_BYTES: u64 = 4 * 1024 * 1024;
/// 单个窗口的总超时（连接 + 传完），按最慢也能 40 KB/s 估。
const WINDOW_TIMEOUT: Duration = Duration::from_secs(120);
/// 同一个源重试几次再换下一个；重试会从 `.part` 断点接着下。
const URL_ATTEMPTS: u32 = 2;
/// 整场重新分人用的 pyannote 3.0 分段模型。
const SEGMENTATION_FILE: &str = "sherpa-onnx-pyannote-segmentation-3-0.onnx";

/// 会后整场重新分人的分段模型；只有用到时才下载，不算进识别模型的总量。
pub const DIARIZATION_FILES: &[ModelFile] = &[ModelFile {
    relative_path: SEGMENTATION_FILE,
    urls: &[
        "https://huggingface.co/csukuangfj/sherpa-onnx-pyannote-segmentation-3-0/resolve/main/model.onnx",
        "https://hf-mirror.com/csukuangfj/sherpa-onnx-pyannote-segmentation-3-0/resolve/main/model.onnx",
    ],
    versions: &[ModelVersion {
        size: 5_992_913,
        sha256: "220ad67ca923bef2fa91f2390c786097bf305bceb5e261d4af67b38e938e1079",
    }],
}];

/// SenseVoice 识别模型（中/英/日/韩/粤）。
pub const SENSE_VOICE_FILES: &[ModelFile] = &[
    ModelFile {
        relative_path: "sense-voice/model.int8.onnx",
        urls: &[
            "https://huggingface.co/csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17/resolve/main/model.int8.onnx",
            "https://hf-mirror.com/csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17/resolve/main/model.int8.onnx",
        ],
        versions: &[ModelVersion {
            size: 239_233_841,
            sha256: "c71f0ce00bec95b07744e116345e33d8cbbe08cef896382cf907bf4b51a2cd51",
        }],
    },
    ModelFile {
        relative_path: "sense-voice/tokens.txt",
        urls: &[
            "https://huggingface.co/csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17/resolve/main/tokens.txt",
            "https://hf-mirror.com/csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17/resolve/main/tokens.txt",
        ],
        versions: &[ModelVersion {
            size: 315_894,
            sha256: "f449eb28dc567533d7fa59be34e2abca8784f771850c78a47fb731a31429a1dc",
        }],
    },
];

pub const WHISPER_BASE_FILES: &[ModelFile] = &[
    ModelFile {
        relative_path: "whisper-base/base-encoder.int8.onnx",
        urls: &[
            "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-base/resolve/main/base-encoder.int8.onnx",
            "https://hf-mirror.com/csukuangfj/sherpa-onnx-whisper-base/resolve/main/base-encoder.int8.onnx",
        ],
        versions: &[ModelVersion {
            size: 29_120_534,
            sha256: "0b8fb1304b6109976038efff5ace81720e00386f3ff6b54ee8c75291ca0a1e11",
        }],
    },
    ModelFile {
        relative_path: "whisper-base/base-decoder.int8.onnx",
        urls: &[
            "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-base/resolve/main/base-decoder.int8.onnx",
            "https://hf-mirror.com/csukuangfj/sherpa-onnx-whisper-base/resolve/main/base-decoder.int8.onnx",
        ],
        versions: &[ModelVersion {
            size: 130_672_026,
            sha256: "9759d217388a01b3a4c7c15533201067b48ae819c4daafc8624e64b9409dc02d",
        }],
    },
    ModelFile {
        relative_path: "whisper-base/base-tokens.txt",
        urls: &[
            "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-base/resolve/main/base-tokens.txt",
            "https://hf-mirror.com/csukuangfj/sherpa-onnx-whisper-base/resolve/main/base-tokens.txt",
        ],
        versions: &[ModelVersion {
            size: 816_730,
            sha256: "b34b360dbb493e781e479794586d661700670d65564001f23024971d1f2fa126",
        }],
    },
];

pub const WHISPER_SMALL_FILES: &[ModelFile] = &[
    ModelFile {
        relative_path: "whisper-small/small-encoder.int8.onnx",
        urls: &[
            "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-small/resolve/main/small-encoder.int8.onnx",
            "https://hf-mirror.com/csukuangfj/sherpa-onnx-whisper-small/resolve/main/small-encoder.int8.onnx",
        ],
        versions: &[ModelVersion {
            size: 112_442_483,
            sha256: "4cbe7b22fa9026b843b60a68640c747de05bafb1a11b57edc0e66c232d9f33a9",
        }],
    },
    ModelFile {
        relative_path: "whisper-small/small-decoder.int8.onnx",
        urls: &[
            "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-small/resolve/main/small-decoder.int8.onnx",
            "https://hf-mirror.com/csukuangfj/sherpa-onnx-whisper-small/resolve/main/small-decoder.int8.onnx",
        ],
        versions: &[ModelVersion {
            size: 262_226_114,
            sha256: "acad50b5c782696e91b55914cc5ab4f756f1532f76e22aa6fc615f39fb69a8ee",
        }],
    },
    ModelFile {
        relative_path: "whisper-small/small-tokens.txt",
        urls: &[
            "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-small/resolve/main/small-tokens.txt",
            "https://hf-mirror.com/csukuangfj/sherpa-onnx-whisper-small/resolve/main/small-tokens.txt",
        ],
        versions: &[ModelVersion {
            size: 816_730,
            sha256: "b34b360dbb493e781e479794586d661700670d65564001f23024971d1f2fa126",
        }],
    },
];

/// 静音检测与声纹模型：所有识别模型共用。
pub const SHARED_FILES: &[ModelFile] = &[
    ModelFile {
        relative_path: "silero_vad.onnx",
        urls: &[
            "https://huggingface.co/csukuangfj/vad/resolve/main/silero_vad.onnx",
            "https://hf-mirror.com/csukuangfj/vad/resolve/main/silero_vad.onnx",
        ],
        versions: &[ModelVersion {
            size: 1_807_522,
            sha256: "a35ebf52fd3ce5f1469b2a36158dba761bc47b973ea3382b3186ca15b1f5af28",
        }],
    },
    ModelFile {
        relative_path: SPEAKER_FILE,
        urls: &[
            "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-recongition-models/3dspeaker_speech_campplus_sv_zh-cn_16k-common.onnx",
            "https://hf-mirror.com/csukuangfj/speaker-embedding-models/resolve/main/3dspeaker_speech_campplus_sv_zh-cn_16k-common.onnx",
        ],
        versions: &[
            ModelVersion {
                size: 28_281_139,
                sha256: "e6af4d4c444f3dab01d991bb9b7d5af98eb979e329f6c8880a19d5553561ed25",
            },
            // 2026-11 重新导出只改了 AveragePool 参数，声纹与旧文件一致，旧文件继续接受。
            ModelVersion {
                size: 28_281_138,
                sha256: "f682b514c05d947ee3fa91cd6ec6c5c7543479a128373fa29b1faedccd21fd11",
            },
        ],
    },
];

/// 某个识别模型需要的全部文件：自己的权重加上共用的 VAD / 声纹。
pub fn files_for(model: AsrModel) -> Vec<&'static ModelFile> {
    let own: &[ModelFile] = match model {
        AsrModel::SenseVoice => SENSE_VOICE_FILES,
        AsrModel::WhisperBase => WHISPER_BASE_FILES,
        AsrModel::WhisperSmall => WHISPER_SMALL_FILES,
    };
    own.iter().chain(SHARED_FILES.iter()).collect()
}

/// 断句模型（Silero VAD），随任一识别模型一起下载。
pub fn vad_files() -> Vec<&'static ModelFile> {
    SHARED_FILES
        .iter()
        .filter(|file| file.relative_path == VAD_FILE)
        .collect()
}

/// 声纹模型（CAM++），随任一识别模型一起下载。
pub fn speaker_files() -> Vec<&'static ModelFile> {
    SHARED_FILES
        .iter()
        .filter(|file| file.relative_path == SPEAKER_FILE)
        .collect()
}

/// 会后整场重新分人的分段模型，只在用到时下载。
pub fn diarization_files() -> Vec<&'static ModelFile> {
    DIARIZATION_FILES.iter().collect()
}

/// 是否是国内镜像地址（用于优先顺序）。
pub fn is_china_mirror_url(url: &str) -> bool {
    let host = host_of(url).to_ascii_lowercase();
    host == "hf-mirror.com"
        || host.ends_with(".hf-mirror.com")
        || host == "modelscope.cn"
        || host.ends_with(".modelscope.cn")
}

/// 排下载顺序：优先国内镜像或优先官方，其余保留作回退。
pub fn order_urls<'a>(urls: &'a [&'a str], prefer_china_mirror: bool) -> Vec<&'a str> {
    let mut ordered: Vec<&str> = urls.to_vec();
    ordered.sort_by_key(|url| is_china_mirror_url(url) != prefer_china_mirror);
    ordered
}

/// 模型目录与下载行为。
pub struct ModelStore {
    root: PathBuf,
    /// true 时先试国内镜像，再试官方源。
    pub prefer_china_mirror: bool,
}

impl ModelStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            prefer_china_mirror: true,
        }
    }

    /// 数据目录下的 `models/`。
    pub fn from_paths() -> Self {
        Self::new(paths::paths().models())
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn path_of(&self, relative_path: &str) -> PathBuf {
        self.root
            .join(relative_path.replace('/', std::path::MAIN_SEPARATOR_STR))
    }

    pub fn is_ready(&self, model: AsrModel) -> bool {
        files_for(model).iter().all(|file| self.file_ready(file))
    }

    pub fn is_vad_ready(&self) -> bool {
        SHARED_FILES
            .iter()
            .find(|file| file.relative_path == "silero_vad.onnx")
            .map(|file| self.file_ready(file))
            .unwrap_or(false)
    }

    /// 声纹模型（CAM++）的路径；文件不在时退回模型目录下的同名路径。
    pub fn speaker_model_path(&self) -> PathBuf {
        self.path_of(SPEAKER_FILE)
    }

    pub fn is_speaker_ready(&self) -> bool {
        SHARED_FILES
            .iter()
            .find(|file| file.relative_path == SPEAKER_FILE)
            .map(|file| self.file_ready(file))
            .unwrap_or(false)
    }

    /// 分段模型（pyannote 3.0）的路径。
    pub fn segmentation_model_path(&self) -> PathBuf {
        self.path_of(SEGMENTATION_FILE)
    }

    pub fn is_diarization_ready(&self) -> bool {
        DIARIZATION_FILES.iter().all(|file| self.file_ready(file))
    }

    /// 补齐整场重新分人要用的分段模型（约 5.7 MB）。
    pub fn ensure_diarization(
        &self,
        prefer_china_mirror: bool,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<()> {
        self.ensure_files_with_cancel(
            &diarization_files(),
            prefer_china_mirror,
            progress,
            &AtomicBool::new(false),
        )
    }

    /// 补齐声纹模型（CAM++，约 28 MB）；通常随识别模型一起下载，这里供单独修复。
    pub fn ensure_speaker(
        &self,
        prefer_china_mirror: bool,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<()> {
        self.ensure_files_with_cancel(
            &speaker_files(),
            prefer_china_mirror,
            progress,
            &AtomicBool::new(false),
        )
    }

    /// 只补齐 Silero VAD（约 1.8 MB），用于先验证断句而不下载整套识别模型。
    pub fn ensure_vad(
        &self,
        prefer_china_mirror: bool,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<()> {
        self.ensure_files_with_cancel(
            &vad_files(),
            prefer_china_mirror,
            progress,
            &AtomicBool::new(false),
        )
    }

    /// 下载一组模型文件；界面上的取消对任何模型都有效。
    pub fn ensure_files_with_cancel(
        &self,
        files: &[&ModelFile],
        prefer_china_mirror: bool,
        progress: &mut dyn FnMut(u64, u64),
        cancelled: &AtomicBool,
    ) -> Result<()> {
        let total: u64 = files.iter().map(|file| file.size()).sum();
        // 先下小文件：几百 KB 的 tokens 与 VAD 几分钟就能落盘，进度条不会一直贴着 0%。
        let mut ordered: Vec<&ModelFile> = files.to_vec();
        ordered.sort_by_key(|file| file.size());
        let mut done_before = 0u64;
        for file in ordered {
            if cancelled.load(Ordering::Relaxed) {
                return Err(CoreError::Message("下载已取消".into()));
            }
            if self.file_ready(file) {
                done_before += file.size();
                progress(done_before, total);
                continue;
            }
            self.download_file(
                file,
                prefer_china_mirror,
                done_before,
                total,
                progress,
                cancelled,
            )?;
            done_before += file.size();
            progress(done_before, total);
        }
        Ok(())
    }

    /// 已经校验完成的大小，用于进度条与「已下载多少」。
    pub fn verified_bytes_for(&self, model: AsrModel) -> u64 {
        files_for(model)
            .iter()
            .filter(|file| self.file_ready(file))
            .map(|file| file.size())
            .sum()
    }

    pub fn total_bytes_for(&self, model: AsrModel) -> u64 {
        files_for(model).iter().map(|file| file.size()).sum()
    }

    /// 把缺失的文件补齐；`progress(已完成字节, 总字节)` 会被多次调用。
    /// 已就绪的文件直接跳过，不会重复下载。
    pub fn ensure(
        &self,
        model: AsrModel,
        prefer_china_mirror: bool,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<()> {
        self.ensure_with_cancel(
            model,
            prefer_china_mirror,
            progress,
            &AtomicBool::new(false),
        )
    }

    /// 同 `ensure`，但可以在界面点「取消」时停下；已下载的完整文件仍保留。
    pub fn ensure_with_cancel(
        &self,
        model: AsrModel,
        prefer_china_mirror: bool,
        progress: &mut dyn FnMut(u64, u64),
        cancelled: &AtomicBool,
    ) -> Result<()> {
        self.ensure_files_with_cancel(&files_for(model), prefer_china_mirror, progress, cancelled)
    }

    /// 单个模型文件是否已就绪：大小匹配且有 `.ok` 校验标记。
    pub fn file_ready(&self, file: &ModelFile) -> bool {
        let path = self.path_of(file.relative_path);
        fs::metadata(&path)
            .map(|meta| file.fits(meta.len()))
            .unwrap_or(false)
            && sidecar(&path, ".ok").is_file()
    }

    fn download_file(
        &self,
        file: &ModelFile,
        prefer_china_mirror: bool,
        done_before: u64,
        total: u64,
        progress: &mut dyn FnMut(u64, u64),
        cancelled: &AtomicBool,
    ) -> Result<()> {
        let target = self.path_of(file.relative_path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }

        // 文件已经存在（手工放进来或来自旧版本）时只补一次哈希校验。
        if let Ok(meta) = fs::metadata(&target) {
            if file.fits(meta.len()) {
                if let Ok(sha256) = sha256_of(&target) {
                    if file.matches(meta.len(), &sha256) {
                        write_marker(&target, &sha256)?;
                        progress(done_before + file.size(), total);
                        return Ok(());
                    }
                }
            }
        }

        // 每窗请求带总超时：reqwest 的 blocking 客户端没有读超时，源中途断流会永远卡在 read 上，
        // 界面就表现为「一直下载但没有进度」。分成小窗口后，卡住最多损失一个窗口。
        let client = reqwest::blocking::Client::builder()
            .user_agent("HuiYi/0.1")
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(WINDOW_TIMEOUT)
            .build()
            .map_err(|error| CoreError::Message(format!("无法创建下载客户端：{error}")))?;
        // 不认 Range 的源只能整份流完，那条路不能带窗口超时。
        let whole_client = reqwest::blocking::Client::builder()
            .user_agent("HuiYi/0.1")
            .connect_timeout(CONNECT_TIMEOUT)
            .build()
            .map_err(|error| CoreError::Message(format!("无法创建下载客户端：{error}")))?;

        let part = sidecar(&target, ".part");
        let mut last_error = String::new();
        for url in order_urls(file.urls, prefer_china_mirror) {
            // 断流后从 `.part` 接着下，比从头再来更容易走完 200 多 MB 的权重。
            for attempt in 1..=URL_ATTEMPTS {
                if cancelled.load(Ordering::Relaxed) {
                    let _ = fs::remove_file(&part);
                    return Err(CoreError::Message("下载已取消".into()));
                }
                crate::log::debug(&format!(
                    "models: {} 第 {attempt} 次从 {} 下载",
                    file.relative_path,
                    host_of(url)
                ));
                match self.fetch(
                    &client,
                    &whole_client,
                    url,
                    file,
                    &part,
                    done_before,
                    total,
                    progress,
                    cancelled,
                ) {
                    Ok(()) => {
                        let length = fs::metadata(&part)?.len();
                        let sha256 = sha256_of(&part)?;
                        if !file.matches(length, &sha256) {
                            let _ = fs::remove_file(&part);
                            last_error = format!("{url} 校验失败：{length} 字节，sha256 {sha256}");
                            break;
                        }
                        if target.exists() {
                            fs::remove_file(&target)?;
                        }
                        fs::rename(&part, &target)?;
                        write_marker(&target, &sha256)?;
                        return Ok(());
                    }
                    Err(error) => {
                        if cancelled.load(Ordering::Relaxed) {
                            let _ = fs::remove_file(&part);
                            return Err(CoreError::Message("下载已取消".into()));
                        }
                        crate::log::debug(&format!(
                            "models: {} 走 {} 失败：{error}",
                            file.relative_path,
                            host_of(url)
                        ));
                        last_error = format!("{url}：{error}");
                    }
                }
            }
        }
        Err(CoreError::Message(format!(
            "下载 {} 失败：{last_error}",
            file.relative_path
        )))
    }

    /// 分窗下载到 `.part`：已有的部分用 `Range` 接着补，源不认 Range 就整份流。
    fn fetch(
        &self,
        client: &reqwest::blocking::Client,
        whole_client: &reqwest::blocking::Client,
        url: &str,
        file: &ModelFile,
        part: &Path,
        done_before: u64,
        total: u64,
        progress: &mut dyn FnMut(u64, u64),
        cancelled: &AtomicBool,
    ) -> Result<()> {
        let mut have = fs::metadata(part).map(|meta| meta.len()).unwrap_or(0);
        if have > file.max_size() {
            let _ = fs::remove_file(part);
            have = 0;
        }
        progress(done_before + have, total);
        let size = file.size();
        while have < size && !file.fits(have) {
            if cancelled.load(Ordering::Relaxed) {
                return Err(CoreError::Message("下载已取消".into()));
            }
            let start = have;
            let end = (start + WINDOW_BYTES - 1).min(size - 1);
            let mut response = client
                .get(url)
                .header(reqwest::header::RANGE, format!("bytes={start}-{end}"))
                .send()
                .map_err(|error| CoreError::Message(format!("网络错误：{error}")))?;
            let status = response.status();
            if status.as_u16() == 416 {
                // 这个源没有更多字节了，交给外面的大小与哈希校验判定。
                break;
            }
            if status.as_u16() == 200 {
                return self.stream_whole(
                    whole_client,
                    url,
                    file,
                    part,
                    done_before,
                    total,
                    progress,
                    cancelled,
                );
            }
            if !status.is_success() {
                return Err(CoreError::Message(format!("HTTP {}", status.as_u16())));
            }
            let mut out = fs::OpenOptions::new()
                .append(true)
                .create(true)
                .open(part)?;
            let mut buffer = vec![0u8; 1 << 16];
            let mut written = 0u64;
            loop {
                if cancelled.load(Ordering::Relaxed) {
                    return Err(CoreError::Message("下载已取消".into()));
                }
                let n = response
                    .read(&mut buffer)
                    .map_err(|error| CoreError::Message(format!("读取响应失败：{error}")))?;
                if n == 0 {
                    break;
                }
                out.write_all(&buffer[..n])?;
                written += n as u64;
                have += n as u64;
                progress(done_before + have, total);
            }
            out.flush()?;
            let expected = end - start + 1;
            if written < expected {
                if end == size - 1 {
                    // 源上的文件比当前版本小（上游重新导出过），到这就是文件尾，交给哈希校验判定。
                    break;
                }
                return Err(CoreError::Message(format!(
                    "连接中断：本窗 {written}/{expected} 字节"
                )));
            }
        }
        if file.fits(have) {
            Ok(())
        } else {
            Err(CoreError::Message(format!(
                "下载不完整：{have} / {size} 字节"
            )))
        }
    }

    /// 源不认 Range 时的兜底：整份流完，不带窗口超时。
    fn stream_whole(
        &self,
        client: &reqwest::blocking::Client,
        url: &str,
        file: &ModelFile,
        part: &Path,
        done_before: u64,
        total: u64,
        progress: &mut dyn FnMut(u64, u64),
        cancelled: &AtomicBool,
    ) -> Result<()> {
        let mut response = client
            .get(url)
            .send()
            .map_err(|error| CoreError::Message(format!("网络错误：{error}")))?;
        if !response.status().is_success() {
            return Err(CoreError::Message(format!(
                "HTTP {}",
                response.status().as_u16()
            )));
        }
        let mut out = fs::File::create(part)?;
        let mut buffer = vec![0u8; 1 << 16];
        let mut got = 0u64;
        loop {
            if cancelled.load(Ordering::Relaxed) {
                return Err(CoreError::Message("下载已取消".into()));
            }
            let n = response
                .read(&mut buffer)
                .map_err(|error| CoreError::Message(format!("读取响应失败：{error}")))?;
            if n == 0 {
                break;
            }
            out.write_all(&buffer[..n])?;
            got += n as u64;
            progress(done_before + got, total);
        }
        out.flush()?;
        if file.fits(got) {
            Ok(())
        } else {
            Err(CoreError::Message(format!(
                "下载不完整：{got} / {} 字节",
                file.size()
            )))
        }
    }
}

/// 日志里只写主机名，避免把带 token 的完整地址落盘。
fn host_of(url: &str) -> &str {
    url.split("://")
        .nth(1)
        .and_then(|rest| rest.split('/').next())
        .unwrap_or(url)
}

/// 在旁边写 `文件名.ok`，内容是校验通过的哈希。
fn write_marker(path: &Path, sha256: &str) -> Result<()> {
    let marker = sidecar(path, ".ok");
    fs::write(marker, sha256)?;
    Ok(())
}

fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|name| name.to_os_string())
        .unwrap_or_default();
    name.push(suffix);
    path.with_file_name(name)
}

/// 计算文件 SHA-256，返回小写十六进制。
pub fn sha256_of(path: &Path) -> Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 16];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn every_model_file_has_pinned_metadata() {
        for file in SENSE_VOICE_FILES
            .iter()
            .chain(WHISPER_BASE_FILES)
            .chain(WHISPER_SMALL_FILES)
            .chain(SHARED_FILES)
            .chain(DIARIZATION_FILES)
        {
            assert!(file.size() > 0, "{} 大小未知", file.relative_path);
            assert!(
                !file.relative_path.starts_with('/'),
                "{} 必须是相对路径",
                file.relative_path
            );
            assert!(!file.urls.is_empty(), "{} 没有下载地址", file.relative_path);
            for url in file.urls {
                assert!(
                    url.starts_with("https://"),
                    "{} 地址不是 https",
                    file.relative_path
                );
            }
            for version in file.versions {
                assert_eq!(version.sha256.len(), 64);
                assert!(version.sha256.chars().all(|c| c.is_ascii_hexdigit()));
                assert!(file.fits(version.size));
                assert!(file.matches(version.size, version.sha256));
            }
            // 错一个字节就不接受。
            assert!(!file.matches(file.size() + 1, file.versions[0].sha256));
        }
    }

    #[test]
    fn every_model_file_can_fall_back_to_a_china_mirror() {
        // 官方源在国内经常连不上：默认先走镜像，官方地址留着兜底。
        for file in SENSE_VOICE_FILES
            .iter()
            .chain(WHISPER_BASE_FILES)
            .chain(WHISPER_SMALL_FILES)
            .chain(SHARED_FILES)
            .chain(DIARIZATION_FILES)
        {
            let ordered = order_urls(file.urls, true);
            assert!(
                is_china_mirror_url(ordered[0]),
                "{} 没有可用的国内镜像",
                file.relative_path
            );
            assert!(ordered.len() > 1, "{} 只有一个下载地址", file.relative_path);
        }
    }

    #[test]
    fn resume_bound_covers_every_accepted_version() {
        let file = SHARED_FILES
            .iter()
            .find(|file| file.versions.len() > 1)
            .expect("声纹模型应有两个可接受版本");
        assert_eq!(
            file.max_size(),
            file.versions.iter().map(|version| version.size).max().unwrap()
        );
        // 续传上界不能只看当前版本，否则旧版本会被当成「下超了」删掉。
        assert!(file.fits(file.size() - 1));
        assert!(file.max_size() >= file.size() - 1);
    }

    #[test]
    fn logs_only_the_host() {
        assert_eq!(
            host_of("https://hf-mirror.com/csukuangfj/x/resolve/main/model.onnx"),
            "hf-mirror.com"
        );
        assert_eq!(host_of("not-a-url"), "not-a-url");
    }

    #[test]
    fn mirror_preference_reorders_but_keeps_all_urls() {
        let urls = [
            "https://huggingface.co/a.onnx",
            "https://hf-mirror.com/a.onnx",
        ];
        let mirror_first = order_urls(&urls, true);
        assert!(is_china_mirror_url(mirror_first[0]));
        assert_eq!(mirror_first.len(), urls.len());
        let official_first = order_urls(&urls, false);
        assert!(!is_china_mirror_url(official_first[0]));
        assert_eq!(official_first.len(), urls.len());
    }

    #[test]
    fn empty_store_is_not_ready() {
        let dir = tempfile::tempdir().unwrap();
        let store = ModelStore::new(dir.path());
        assert!(!store.is_ready(AsrModel::SenseVoice));
        assert!(!store.is_vad_ready());
        assert_eq!(store.verified_bytes_for(AsrModel::SenseVoice), 0);
        assert!(store.total_bytes_for(AsrModel::SenseVoice) > 0);
    }

    #[test]
    fn cancelled_download_stops_before_any_network() {
        let dir = tempfile::tempdir().unwrap();
        let store = ModelStore::new(dir.path());
        let cancelled = AtomicBool::new(true);
        let error = store
            .ensure_with_cancel(AsrModel::SenseVoice, false, &mut |_, _| {}, &cancelled)
            .unwrap_err()
            .to_string();
        assert!(error.contains("下载已取消"), "{error}");
    }

    #[test]
    fn auxiliary_models_have_their_own_listings() {
        assert_eq!(vad_files().len(), 1);
        assert_eq!(speaker_files().len(), 1);
        assert_eq!(diarization_files().len(), 1);
        // 断句与声纹同时属于识别模型，单独列出来是为了显示状态与修复。
        let sense = files_for(AsrModel::SenseVoice);
        assert!(sense
            .iter()
            .any(|file| file.relative_path == "silero_vad.onnx"));
        assert!(sense.iter().any(|file| file.relative_path
            == speaker_files()[0].relative_path));
        // 分段模型不拖累识别模型的下载体积。
        assert!(sense
            .iter()
            .all(|file| !diarization_files()
                .iter()
                .any(|extra| extra.relative_path == file.relative_path)));
    }

    #[test]
    fn sha256_matches_known_digest() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("abc.txt");
        let mut file = fs::File::create(&path).unwrap();
        file.write_all(b"abc").unwrap();
        drop(file);
        assert_eq!(
            sha256_of(&path).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn a_local_file_needs_both_size_and_marker() {
        let dir = tempfile::tempdir().unwrap();
        let store = ModelStore::new(dir.path());
        let file = &SENSE_VOICE_FILES[0];
        let path = store.path_of(file.relative_path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();

        // 空文件 + 校验标记：尺寸不对，不算就绪。
        fs::write(&path, b"").unwrap();
        write_marker(&path, file.versions[0].sha256).unwrap();
        assert!(!store.file_ready(file));

        // 补到正确尺寸（稀疏文件，不占磁盘）：这次算就绪。
        let handle = fs::OpenOptions::new().write(true).open(&path).unwrap();
        handle.set_len(file.size()).unwrap();
        drop(handle);
        assert!(store.file_ready(file));

        // 标记被删掉（例如用户手工拷贝），即便尺寸对也不信任。
        fs::remove_file(sidecar(&path, ".ok")).unwrap();
        assert!(!store.file_ready(file));

        // 接受任意一个已登记版本：换回旧的声纹文件也不该重新下载。
        let speaker = SHARED_FILES
            .iter()
            .find(|file| file.relative_path == SPEAKER_FILE)
            .unwrap();
        assert!(speaker.matches(speaker.versions[1].size, speaker.versions[1].sha256));
        assert!(speaker.fits(speaker.versions[1].size));
    }
}
