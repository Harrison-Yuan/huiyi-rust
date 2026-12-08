//! 词库：把术语的别名、常见误听写法替换成正确写法。
//!
//! 存在 `glossary.json`；设置里的「词库」开关控制是否在听写时应用。
//! 拼音近似匹配与繁简归一留到后续，目前是大小写不敏感的精确替换。
//! 参考实现：`huiyi/src/HuiYi.Core/Glossary.cs`、`HeardText.cs`。

use crate::error::Result;
use crate::log;
use crate::session::LineFix;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// 一个术语：正确写法、别名与常见误听写法。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Term {
    pub term: String,
    pub aliases: Vec<String>,
    pub misheard: Vec<String>,
}

impl Term {
    /// 需要被替换成 `term` 的写法，长的优先。
    fn candidates(&self) -> Vec<&str> {
        let mut list: Vec<&str> = self
            .aliases
            .iter()
            .chain(self.misheard.iter())
            .map(String::as_str)
            .map(str::trim)
            .filter(|text| text.chars().count() >= 2)
            .collect();
        list.sort_by_key(|text| std::cmp::Reverse(text.chars().count()));
        list.dedup();
        list
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Glossary {
    pub terms: Vec<Term>,
}

impl Glossary {
    /// 从 `glossary.json` 读取；读不出来就当空词库。
    pub fn load(path: &Path) -> Self {
        match fs::read_to_string(path) {
            Ok(text) => match serde_json::from_str::<Glossary>(&text) {
                Ok(glossary) => glossary,
                Err(error) => {
                    log::debug(format!("glossary: 无法解析 ({error})"));
                    Glossary::default()
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Glossary::default(),
            Err(error) => {
                log::debug(format!("glossary: 读取失败 ({})", error.kind()));
                Glossary::default()
            }
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let json = serde_json::to_string_pretty(self)?;
        let temp = path.with_extension("json.tmp");
        fs::write(&temp, json)?;
        fs::rename(temp, path)?;
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.terms
            .iter()
            .all(|term| term.term.trim().is_empty() || term.candidates().is_empty())
    }

    /// 新增或更新一个术语（按 `term` 匹配）；术语为空时忽略。
    pub fn upsert(&mut self, mut term: Term) -> bool {
        term.term = term.term.trim().to_string();
        if term.term.is_empty() {
            return false;
        }
        normalize_list(&mut term.aliases);
        normalize_list(&mut term.misheard);
        match self
            .terms
            .iter_mut()
            .find(|existing| existing.term == term.term)
        {
            Some(existing) => *existing = term,
            None => self.terms.push(term),
        }
        true
    }

    pub fn remove(&mut self, term: &str) -> bool {
        let before = self.terms.len();
        self.terms.retain(|item| item.term != term);
        self.terms.len() != before
    }

    /// 替换文本里的别名与误听写法，返回新文本与改动明细。
    pub fn apply(&self, text: &str) -> (String, Vec<LineFix>) {
        let mut output = text.to_string();
        let mut fixes: Vec<LineFix> = Vec::new();
        for term in &self.terms {
            let correct = term.term.trim();
            if correct.is_empty() {
                continue;
            }
            for candidate in term.candidates() {
                if candidate.eq_ignore_ascii_case(correct) {
                    continue;
                }
                let (next, replaced) = replace_all(&output, candidate, correct);
                if replaced == 0 {
                    continue;
                }
                output = next;
                let fix = LineFix {
                    from: candidate.to_string(),
                    to: correct.to_string(),
                };
                if !fixes.contains(&fix) {
                    fixes.push(fix);
                }
            }
        }
        (output, fixes)
    }
}

/// 大小写不敏感地替换所有出现的位置；返回替换次数。
fn replace_all(text: &str, needle: &str, replacement: &str) -> (String, usize) {
    if needle.is_empty() || text.is_empty() {
        return (text.to_string(), 0);
    }
    let mut output = String::with_capacity(text.len());
    let mut rest = text;
    let mut count = 0;
    // 每轮都从当前位置往后找，替换后不会重复扫描刚写进去的内容。
    while let Some(index) = find_ignore_ascii_case(rest, needle) {
        output.push_str(&rest[..index]);
        output.push_str(replacement);
        rest = &rest[index + needle.len()..];
        count += 1;
        if count > 64 {
            break;
        }
    }
    output.push_str(rest);
    (output, count)
}

/// 只对 ASCII 做大小写不敏感匹配，避免改坏中文与 emoji。
fn find_ignore_ascii_case(text: &str, needle: &str) -> Option<usize> {
    if !needle.is_ascii() {
        return text.find(needle);
    }
    let haystack = text.as_bytes();
    let pattern = needle.as_bytes();
    if pattern.len() > haystack.len() {
        return None;
    }
    (0..=haystack.len() - pattern.len())
        .find(|&index| haystack[index..index + pattern.len()].eq_ignore_ascii_case(pattern))
}

/// 词库文件放在数据目录下。
pub fn file_in(dir: &Path) -> PathBuf {
    dir.join("glossary.json")
}

fn normalize_list(list: &mut Vec<String>) {
    for item in list.iter_mut() {
        *item = item.trim().to_string();
    }
    list.retain(|item| !item.is_empty());
    let mut seen = std::collections::HashSet::new();
    list.retain(|item| seen.insert(item.clone()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn glossary() -> Glossary {
        Glossary {
            terms: vec![
                Term {
                    term: "Kubernetes".into(),
                    aliases: vec!["k8s".into()],
                    misheard: vec!["库伯耐提斯".into()],
                },
                Term {
                    term: "灰度".into(),
                    aliases: vec![],
                    misheard: vec!["灰度发布".into()],
                },
            ],
        }
    }

    #[test]
    fn replaces_aliases_and_misheard_words() {
        let (text, fixes) = glossary().apply("我们用 K8S 和库伯耐提斯，灰度发布下周开始。");
        assert_eq!(text, "我们用 Kubernetes 和Kubernetes，灰度下周开始。");
        assert_eq!(fixes.len(), 3);
        assert!(fixes.iter().any(|fix| fix.from == "k8s" && fix.to == "Kubernetes"));
        assert!(fixes
            .iter()
            .any(|fix| fix.from == "库伯耐提斯" && fix.to == "Kubernetes"));
        assert!(fixes
            .iter()
            .any(|fix| fix.from == "灰度发布" && fix.to == "灰度"));
    }

    #[test]
    fn leaves_text_without_terms_alone() {
        let (text, fixes) = glossary().apply("今天天气不错");
        assert_eq!(text, "今天天气不错");
        assert!(fixes.is_empty());
    }

    #[test]
    fn single_character_aliases_are_ignored() {
        let glossary = Glossary {
            terms: vec![Term {
                term: "阿尔法".into(),
                aliases: vec!["阿".into()],
                misheard: vec![],
            }],
        };
        let (text, fixes) = glossary.apply("阿今天来了");
        assert_eq!(text, "阿今天来了");
        assert!(fixes.is_empty());
    }

    #[test]
    fn glossary_round_trips_on_disk() {
        let dir = tempdir().unwrap();
        let path = file_in(dir.path());
        glossary().save(&path).unwrap();
        let loaded = Glossary::load(&path);
        assert_eq!(loaded.terms.len(), 2);
        assert_eq!(loaded.terms[0].term, "Kubernetes");
        assert!(Glossary::load(&dir.path().join("missing.json")).is_empty());
    }

    #[test]
    fn upsert_replaces_and_trims_and_remove_drops() {
        let mut glossary = Glossary::default();
        assert!(glossary.upsert(Term {
            term: "  飞书 ".into(),
            aliases: vec![" lark ".into(), "".into()],
            misheard: vec!["飞书".into(), "飞书".into()],
        }));
        assert!(!glossary.upsert(Term::default()), "空术语应当被忽略");
        assert_eq!(glossary.terms[0].term, "飞书");
        assert_eq!(glossary.terms[0].aliases, vec!["lark".to_string()]);
        assert_eq!(glossary.terms[0].misheard, vec!["飞书".to_string()]);

        assert!(glossary.upsert(Term {
            term: "飞书".into(),
            aliases: vec!["feishu".into()],
            misheard: vec![],
        }));
        assert_eq!(glossary.terms.len(), 1);
        assert_eq!(glossary.terms[0].aliases, vec!["feishu".to_string()]);

        assert!(glossary.remove("飞书"));
        assert!(!glossary.remove("飞书"));
        assert!(glossary.terms.is_empty());
    }
}
