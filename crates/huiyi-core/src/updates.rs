//! 版本检查：从 GitHub Releases 找最新正式版，并解析更新说明里的要点。
//!
//! 只做「发现新版本」提示，不在后台下载或替换安装包；打包与自动更新交给发布流程。

use serde::{Deserialize, Serialize};
use std::time::Duration;

const USER_AGENT: &str = "Meetra-Updater/1.0";
const TIMEOUT_SECONDS: u64 = 12;

/// GitHub Release 的基本字段。
#[derive(Deserialize, Clone, Debug, Default)]
pub struct Release {
    #[serde(default, rename = "tag_name")]
    pub tag_name: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub body: String,
    #[serde(default, rename = "html_url")]
    pub html_url: String,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub draft: bool,
}

/// 检查结果，界面直接展示。
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheck {
    pub current: String,
    pub latest: String,
    pub has_update: bool,
    pub notes: Vec<String>,
    pub url: String,
}

/// 取 `v1.2.3` / `1.2.3-beta.1` 这样的版本号前三位做比较。
pub fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let trimmed = text.trim();
    let trimmed = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    let core = trimmed.split(['-', '+']).next().unwrap_or(trimmed);
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().unwrap_or(0);
    let patch = parts.next().unwrap_or("0").parse().unwrap_or(0);
    Some((major, minor, patch))
}

/// `latest` 是否比 `current` 新。
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(latest), Some(current)) => latest > current,
        _ => false,
    }
}

/// 从 Markdown 里挑出更新要点：跳过「下载」小节，遇到 `---` 停止，去掉链接与加粗。
pub fn bullets(markdown: &str) -> Vec<String> {
    let link_at_end = match regex::Regex::new(
        r"\s*\[[^\]]+\]\([^)]+\)(\s*·\s*\[[^\]]+\]\([^)]+\))*\s*$",
    ) {
        Ok(regex) => regex,
        Err(_) => return Vec::new(),
    };
    let link = match regex::Regex::new(r"\[([^\]]+)\]\([^)]+\)") {
        Ok(regex) => regex,
        Err(_) => return Vec::new(),
    };

    let mut out = Vec::new();
    let mut section = String::new();
    for raw in markdown.split('\n') {
        let line = raw.trim();
        if line == "---" {
            break;
        }
        if let Some(title) = line.strip_prefix('#') {
            section = title.trim().to_string();
        } else if let Some(item) = line.strip_prefix("- ") {
            if section == "下载" {
                continue;
            }
            let stripped = link_at_end.replace(item, "");
            let text = link.replace_all(stripped.trim(), "$1");
            let text = text.replace("**", "");
            let text = text.trim().trim_end_matches('·').trim();
            if !text.is_empty() {
                out.push(text.to_string());
            }
        }
    }
    out
}

/// 解析 GitHub `releases/latest` 的 JSON；单独拆出来方便测试。
pub fn parse_release(json: &str) -> Result<Release, String> {
    let release: Release =
        serde_json::from_str(json).map_err(|error| format!("发布信息无法解析：{error}"))?;
    if release.tag_name.trim().is_empty() {
        return Err("发布信息缺少版本号".into());
    }
    Ok(release)
}

/// 查 GitHub 上最新正式版；不下载任何东西。
pub fn fetch_latest(repo: &str) -> Result<Release, String> {
    let repo = repo.trim().trim_matches('/');
    if repo.is_empty() {
        return Err("还没有配置更新仓库".into());
    }
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(TIMEOUT_SECONDS))
        .user_agent(USER_AGENT)
        .build()
        .map_err(|error| format!("无法创建 HTTP 客户端：{error}"))?;
    let response = client
        .get(url)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .send()
        .map_err(|error| format!("网络错误：{error}"))?;
    let status = response.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        return Err("仓库还没有发布版本".into());
    }
    if !status.is_success() {
        return Err(format!("检查更新失败：HTTP {}", status.as_u16()));
    }
    let text = response
        .text()
        .map_err(|error| format!("读取发布信息失败：{error}"))?;
    parse_release(&text)
}

/// 当前版本与远端最新版比较；有更新时带上更新要点。
pub fn check(repo: &str, current: &str) -> Result<UpdateCheck, String> {
    let release = fetch_latest(repo)?;
    if release.prerelease || release.draft {
        return Err("最新发布还是预览版".into());
    }
    let latest = release
        .tag_name
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_string();
    let notes = bullets(&release.body);
    Ok(UpdateCheck {
        current: current.to_string(),
        has_update: is_newer(&latest, current),
        latest,
        notes,
        url: release.html_url,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions_with_prefix_and_prerelease() {
        assert_eq!(parse_version("v1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_version("0.1"), Some((0, 1, 0)));
        assert_eq!(parse_version("1.2.3-beta.1"), Some((1, 2, 3)));
        assert!(parse_version("abc").is_none());

        assert!(is_newer("0.2.0", "0.1.9"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.0.9", "0.1.0"));
        assert!(!is_newer("v1.0.0", "1.0.1"));
        assert!(!is_newer("nonsense", "1.0.0"));
    }

    #[test]
    fn bullets_skip_download_section_and_links() {
        let markdown = concat!(
            "## 更新\n",
            "- 修复同步冲突 · [查看详情](https://example.com/issue/1)\n",
            "- **新增** 配对导入 [文档](https://example.com/doc)\n",
            "## 下载\n",
            "- [macOS DMG](https://example.com/a.dmg)\n",
            "---\n",
            "- 这一行之后都不要\n",
        );
        assert_eq!(
            bullets(markdown),
            vec![
                "修复同步冲突".to_string(),
                "新增 配对导入".to_string()
            ]
        );
    }

    #[test]
    fn bullets_ignore_empty_input() {
        assert!(bullets("").is_empty());
        assert!(bullets("## 下载\n- [DMG](x)").is_empty());
    }

    #[test]
    fn parses_release_json() {
        let json = r###"{
            "tag_name": "v0.2.0",
            "name": "Meetra 0.2.0",
            "body": "## 更新\n- 新增云同步\n",
            "html_url": "https://github.com/example/repo/releases/tag/v0.2.0",
            "prerelease": false,
            "draft": false
        }"###;
        let release = parse_release(json).unwrap();
        assert_eq!(release.tag_name, "v0.2.0");
        assert_eq!(bullets(&release.body), vec!["新增云同步".to_string()]);
        assert!(parse_release("{}").is_err());
    }
}
