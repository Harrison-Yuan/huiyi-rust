//! 纪要模板：15 个内置模板 + 用户自定义模板（`templates.json`）。
//!
//! 模板决定纪要分几块、每块写什么；`conclusions` / `todos` 是固定 key，
//! 分别落在纪要的结论与待办列表里，其它 key 落在分区列表。
//! 参考实现：`huiyi/src/HuiYi.Core/NoteTemplates.cs`。

use crate::error::Result;
use crate::log;
use std::fs;
use std::path::{Path, PathBuf};

/// 纪要里的一块内容。
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct TemplateSection {
    /// AI 返回 JSON 里用的 key；`conclusions` / `todos` 是固定 key。
    pub key: String,
    pub title: String,
    /// 这一块写什么。
    pub instruction: String,
    /// 每条是否带负责人。
    pub owner: bool,
    /// 每条是否带截止时间。
    pub due: bool,
    /// `check`（已定）、`todo`（待办）、`dot`（普通）、`warn`（风险）。
    pub style: String,
}

/// 一个纪要模板；内置模板只读，用户的模板存在 `templates.json`。
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct NoteTemplate {
    pub id: String,
    pub name: String,
    pub category: String,
    pub description: String,
    /// 最需要关注什么，写进提示词。
    pub focus: String,
    /// 是否生成议题时间线。
    pub topics: bool,
    /// 是否生成鱼骨图（原因分析）。
    pub fishbone: bool,
    /// 是否生成术语表。
    pub terms: bool,
    pub sections: Vec<TemplateSection>,
    /// 内置模板不能删改。
    pub built_in: bool,
}

impl NoteTemplate {
    /// 复制一份作为用户模板，id 换成 `my-xxxxxxxx`。
    pub fn copy_as_mine(&self, name: &str) -> Self {
        let mut copy = self.clone();
        copy.id = format!("my-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
        copy.name = name.to_string();
        copy.category = "我的模板".into();
        copy.built_in = false;
        copy
    }
}

fn section(key: &str, title: &str, instruction: &str, style: &str) -> TemplateSection {
    TemplateSection {
        key: key.into(),
        title: title.into(),
        instruction: instruction.into(),
        owner: false,
        due: false,
        style: style.into(),
    }
}

fn owned(mut section: TemplateSection) -> TemplateSection {
    section.owner = true;
    section
}

fn dated(mut section: TemplateSection) -> TemplateSection {
    section.due = true;
    section
}

fn decisions(title: &str) -> TemplateSection {
    section(
        "conclusions",
        title,
        "会上明确定下来、大家达成一致的事项，每条一句；没有明确定下的不要写",
        "check",
    )
}

fn todos(title: &str) -> TemplateSection {
    TemplateSection {
        key: "todos".into(),
        title: title.into(),
        instruction:
            "有人认领的具体行动，每条以动词开头；负责人写实际去做的人，截止时间写成具体日期".into(),
        owner: true,
        due: true,
        style: "todo".into(),
    }
}

#[allow(clippy::too_many_arguments)]
fn template(
    id: &str,
    name: &str,
    category: &str,
    description: &str,
    focus: &str,
    topics: bool,
    fishbone: bool,
    sections: Vec<TemplateSection>,
) -> NoteTemplate {
    NoteTemplate {
        id: id.into(),
        name: name.into(),
        category: category.into(),
        description: description.into(),
        focus: focus.into(),
        topics,
        fishbone,
        terms: true,
        sections,
        built_in: true,
    }
}

/// 15 个内置模板，顺序即界面里的顺序。
pub fn builtin() -> Vec<NoteTemplate> {
    vec![
        template(
            "general",
            "通用会议",
            "通用",
            "适合大多数会议：概要、议题时间线、决策、待办。",
            "抓住讨论了什么、定下了什么、接下来谁做什么、什么时候完成。",
            true,
            true,
            vec![decisions("决策与结论"), todos("待办事项")],
        ),
        template(
            "decision",
            "决策会",
            "通用",
            "围绕一个或几个待定事项，记录选项、权衡和最终决定。",
            "这场会是为了做决定：让可选方案、各自的利弊和最终拍板一目了然。",
            false,
            false,
            vec![
                section(
                    "background",
                    "议题背景",
                    "要决定的是什么事，为什么现在要定",
                    "dot",
                ),
                section(
                    "options",
                    "可选方案",
                    "讨论过的每个方案，各用一句话写清主要优缺点",
                    "dot",
                ),
                decisions("最终决定"),
                section(
                    "dissent",
                    "保留意见",
                    "提出过但没有改变决定的反对意见或顾虑",
                    "warn",
                ),
                todos("待办事项"),
            ],
        ),
        template(
            "brainstorm",
            "头脑风暴",
            "通用",
            "收集所有点子，归类并标出值得深入的。",
            "不要漏掉任何一个不同的想法，哪怕还不成熟；相近的归到一起；标出大家最感兴趣的。",
            false,
            false,
            vec![
                section(
                    "ideas",
                    "点子清单",
                    "提出过的每个不同想法，每条一句，尽量按主题归类",
                    "dot",
                ),
                section(
                    "promising",
                    "值得深入",
                    "大家想继续推进的想法，以及原因",
                    "dot",
                ),
                todos("下一步"),
            ],
        ),
        template(
            "weekly",
            "项目周会",
            "项目与研发",
            "进展、风险、决策、待办一目了然，适合周会 / 例会。",
            "按工作线对照计划看进度；尽早暴露风险和阻塞；每条待办都要有负责人和截止日期。",
            true,
            false,
            vec![
                section(
                    "progress",
                    "本周进展",
                    "上次会议以来完成了什么，按工作线或人分条写",
                    "dot",
                ),
                dated(section(
                    "next",
                    "下周计划",
                    "接下来计划做什么，按工作线或人分条写，有时间点就写具体日期",
                    "dot",
                )),
                owned(section(
                    "risks",
                    "风险与问题",
                    "风险、阻塞或延期，每条写清影响",
                    "warn",
                )),
                decisions("决策与结论"),
                todos("待办事项"),
            ],
        ),
        template(
            "standup",
            "每日站会",
            "项目与研发",
            "按人记录昨天、今天和阻塞，五分钟看完。",
            "按人记录：做了什么、要做什么、被什么卡住。越简短越好。",
            false,
            false,
            vec![
                owned(section(
                    "yesterday",
                    "昨日完成",
                    "每个人完成了什么，负责人写这个人",
                    "dot",
                )),
                owned(section(
                    "today",
                    "今日计划",
                    "每个人今天要做什么，负责人写这个人",
                    "dot",
                )),
                owned(section(
                    "blockers",
                    "阻塞问题",
                    "卡住某人的问题，以及谁能帮忙解决",
                    "warn",
                )),
                todos("会后跟进"),
            ],
        ),
        template(
            "kickoff",
            "项目启动会",
            "项目与研发",
            "目标、范围、里程碑、分工和风险。",
            "把目标、做与不做的范围、带日期的里程碑、谁负责什么都定清楚。",
            false,
            false,
            vec![
                section(
                    "goals",
                    "目标与成功标准",
                    "项目要达成什么，怎么衡量成功",
                    "dot",
                ),
                section("scope", "范围", "做哪些，明确不做哪些", "dot"),
                dated(section(
                    "milestones",
                    "里程碑",
                    "每个里程碑以及它的具体日期",
                    "dot",
                )),
                owned(section("roles", "角色分工", "谁负责什么", "dot")),
                section("risks", "风险与依赖", "风险和外部依赖", "warn"),
                todos("待办事项"),
            ],
        ),
        template(
            "requirements",
            "需求评审",
            "项目与研发",
            "确认了哪些需求、还有哪些要澄清、改动和风险。",
            "把已经达成一致的和还没定的分开；记录需求的改动以及改动原因。",
            true,
            false,
            vec![
                section(
                    "summary_req",
                    "需求概述",
                    "需求是什么、给谁用，几句话说清",
                    "dot",
                ),
                section("confirmed", "已确认的需求点", "大家认可的需求点", "check"),
                dated(owned(section(
                    "open",
                    "待澄清问题",
                    "还需要回答的问题，以及该由谁回答",
                    "warn",
                ))),
                section(
                    "changes",
                    "变更与影响",
                    "会上对需求的改动，以及影响到哪些地方",
                    "dot",
                ),
                section("risks", "风险", "对进度、质量或可行性的风险", "warn"),
                decisions("决策与结论"),
                todos("待办事项"),
            ],
        ),
        template(
            "design",
            "技术方案评审",
            "项目与研发",
            "方案要点、备选对比、风险依赖和评审结论。",
            "记录推荐方案、备选方案以及没选它们的原因、评审人的顾虑。",
            true,
            true,
            vec![
                section("proposal", "方案要点", "推荐方案的关键设计点", "dot"),
                section(
                    "alternatives",
                    "备选方案对比",
                    "讨论过的备选方案，以及选或不选的原因",
                    "dot",
                ),
                owned(section(
                    "concerns",
                    "评审意见",
                    "评审人提出的顾虑、问题和建议",
                    "warn",
                )),
                section("risks", "风险与依赖", "技术风险和依赖", "warn"),
                decisions("评审结论"),
                todos("待办事项"),
            ],
        ),
        template(
            "retro",
            "复盘会",
            "项目与研发",
            "做得好的、待改进的、根本原因和改进行动。",
            "具体、对事不对人；每条改进行动都要对应到它要解决的问题。",
            false,
            true,
            vec![
                section(
                    "goal_result",
                    "目标与结果",
                    "原计划是什么，实际结果如何",
                    "dot",
                ),
                section("good", "做得好的", "做得好、要保持的地方", "check"),
                section("bad", "待改进", "出了问题或让人难受的地方", "warn"),
                section(
                    "causes",
                    "根本原因",
                    "问题背后的根本原因，而不只是表面现象",
                    "dot",
                ),
                todos("改进行动"),
            ],
        ),
        template(
            "sales",
            "客户拜访 / 销售沟通",
            "业务与管理",
            "客户需求、痛点、顾虑、预算与决策链、下一步。",
            "留意客户的需求、痛点、异议、预算、时间表和谁拍板；记下我们答应了客户什么。",
            false,
            false,
            vec![
                section(
                    "customer",
                    "客户背景",
                    "客户是谁、现状如何、在场有哪些人",
                    "dot",
                ),
                section("needs", "需求与痛点", "客户需要什么，现在哪里不好用", "dot"),
                section(
                    "concerns",
                    "顾虑与异议",
                    "客户提出的反对意见、疑虑和条件",
                    "warn",
                ),
                dated(section(
                    "budget",
                    "预算、时间与决策链",
                    "预算、时间要求和由谁决定（就会上说到的写）",
                    "dot",
                )),
                section("competitors", "竞品信息", "提到的竞争对手或替代方案", "dot"),
                dated(owned(section(
                    "promises",
                    "我方承诺",
                    "我们答应客户的事",
                    "check",
                ))),
                todos("下一步"),
            ],
        ),
        template(
            "business",
            "经营分析会",
            "业务与管理",
            "关键指标、问题分析、决策和跟进事项。",
            "数字一律照会上原话写；把事实（数字）、分析和决策分开。",
            true,
            true,
            vec![
                section(
                    "metrics",
                    "关键指标",
                    "提到的关键数字，原样写出，带上周期和对比",
                    "dot",
                ),
                section(
                    "issues",
                    "问题与原因",
                    "业务上的问题以及讨论出的原因",
                    "warn",
                ),
                decisions("决策与结论"),
                todos("待办事项"),
            ],
        ),
        template(
            "oneonone",
            "一对一沟通",
            "业务与管理",
            "近况、话题、反馈和需要的支持。",
            "保持私下谈话的语气；记录双向的反馈和对方需要的支持。",
            false,
            false,
            vec![
                section("status", "近况", "对方最近的状态和工作情况", "dot"),
                section("feedback", "反馈", "双方互相给出的反馈", "dot"),
                section(
                    "growth",
                    "成长与支持",
                    "职业发展话题，以及需要的帮助或资源",
                    "dot",
                ),
                todos("待办事项"),
            ],
        ),
        template(
            "interview",
            "面试记录",
            "人事",
            "候选人背景、各维度表现、亮点和疑虑、建议。",
            "根据候选人说的内容公正评价，每条都要有依据；不要编造分数。",
            false,
            false,
            vec![
                section(
                    "background",
                    "候选人背景",
                    "候选人自己介绍的经历和背景",
                    "dot",
                ),
                section(
                    "assessment",
                    "能力评估",
                    "每个维度一条（如专业能力、沟通、解决问题、动机），附上依据",
                    "dot",
                ),
                section("strengths", "亮点", "突出的优势，附上依据", "check"),
                section("doubts", "疑虑", "需要后续核实的顾虑或短板", "warn"),
                section(
                    "recommendation",
                    "结论建议",
                    "面试官明确说出的建议；没说就留空",
                    "dot",
                ),
            ],
        ),
        template(
            "lecture",
            "培训 / 课程笔记",
            "学习与内容",
            "核心观点、知识点、案例、金句和问答。",
            "按学习笔记来写：主要观点、概念和步骤、例子、值得记住的话。",
            true,
            false,
            vec![
                section("ideas", "核心观点", "讲者希望大家记住的主要观点", "dot"),
                section("knowledge", "知识点", "讲到的概念、定义、方法或步骤", "dot"),
                section("cases", "案例", "用来说明的例子和故事", "dot"),
                section("quotes", "金句", "值得记住的话，尽量贴近原话", "dot"),
                section("qa", "问答", "听众的提问和回答", "dot"),
            ],
        ),
        template(
            "podcast",
            "访谈 / 播客",
            "学习与内容",
            "嘉宾背景、主要观点、精彩引用和问答。",
            "记下每位发言人的观点和最精彩的话，分清谁说的。",
            true,
            false,
            vec![
                section("guests", "嘉宾", "嘉宾是谁，按介绍时的说法", "dot"),
                section("views", "主要观点", "表达的主要观点，以及是谁的观点", "dot"),
                section(
                    "quotes",
                    "精彩引用",
                    "印象深刻的话，尽量贴近原话，注明谁说的",
                    "dot",
                ),
                section("qa", "问答要点", "关键的问题和回答", "dot"),
            ],
        ),
    ]
}

pub const DEFAULT_ID: &str = "general";

/// 用户模板的存取；文件不存在时只有内置模板。
pub struct TemplateStore {
    file: PathBuf,
}

impl TemplateStore {
    pub fn open(file: impl Into<PathBuf>) -> Self {
        Self { file: file.into() }
    }

    pub fn path(&self) -> &Path {
        &self.file
    }

    /// 只读用户的模板；读不出来就当没有。
    pub fn mine(&self) -> Vec<NoteTemplate> {
        let text = match fs::read_to_string(&self.file) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
            Err(error) => {
                log::debug(format!("templates: 读取失败 ({})", error.kind()));
                return Vec::new();
            }
        };
        match serde_json::from_str::<Vec<NoteTemplate>>(&text) {
            Ok(mut templates) => {
                for template in &mut templates {
                    template.built_in = false;
                    template.category = if template.category.is_empty() {
                        "我的模板".into()
                    } else {
                        template.category.clone()
                    };
                }
                templates
            }
            Err(error) => {
                log::debug(format!("templates: 无法解析 ({error})"));
                Vec::new()
            }
        }
    }

    /// 内置在前面，用户模板在后面。
    pub fn all(&self) -> Vec<NoteTemplate> {
        let mut all = builtin();
        all.extend(self.mine());
        all
    }

    /// 找不到时退回通用模板。
    pub fn find(&self, id: &str) -> NoteTemplate {
        self.all()
            .into_iter()
            .find(|template| template.id == id)
            .unwrap_or_else(|| builtin().remove(0))
    }

    pub fn save_mine(&self, mine: &[NoteTemplate]) -> Result<()> {
        if let Some(parent) = self.file.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let templates: Vec<NoteTemplate> = mine
            .iter()
            .map(|template| NoteTemplate {
                built_in: false,
                ..template.clone()
            })
            .collect();
        let json = serde_json::to_string_pretty(&templates)?;
        let temp = self.file.with_extension("json.tmp");
        fs::write(&temp, json)?;
        fs::rename(temp, &self.file)?;
        Ok(())
    }

    /// 新增或更新一个用户模板；没有 id 时自动生成。
    pub fn upsert(&self, mut template: NoteTemplate) -> Result<NoteTemplate> {
        if template.id.is_empty() {
            template.id = format!("my-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
        }
        template.built_in = false;
        template.name = template.name.trim().to_string();
        if template.name.is_empty() {
            template.name = "我的模板".into();
        }
        let mut mine = self.mine();
        match mine.iter_mut().find(|item| item.id == template.id) {
            Some(existing) => *existing = template.clone(),
            None => mine.push(template.clone()),
        }
        self.save_mine(&mine)?;
        Ok(template)
    }

    pub fn remove(&self, id: &str) -> Result<bool> {
        let mut mine = self.mine();
        let before = mine.len();
        mine.retain(|template| template.id != id);
        if mine.len() == before {
            return Ok(false);
        }
        self.save_mine(&mine)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn fifteen_builtin_templates_are_read_only() {
        let all = builtin();
        assert_eq!(all.len(), 15);
        assert!(all.iter().all(|template| template.built_in));
        assert_eq!(all[0].id, DEFAULT_ID);
        // 常用模板都要有决策或待办，只记录内容的模板（面试、课程、播客）可以没有。
        let record_only = ["interview", "lecture", "podcast"];
        assert!(all
            .iter()
            .filter(|template| !record_only.contains(&template.id.as_str()))
            .all(|template| template
                .sections
                .iter()
                .any(|section| section.key == "conclusions" || section.key == "todos")));
    }

    #[test]
    fn user_templates_round_trip_and_fall_back() {
        let dir = tempdir().unwrap();
        let store = TemplateStore::open(dir.path().join("templates.json"));
        assert_eq!(store.all().len(), 15);

        let mut copy = store.find("weekly").copy_as_mine("我的周会");
        copy.focus = "只看风险和待办".into();
        let saved = store.upsert(copy).unwrap();
        assert!(saved.id.starts_with("my-"));
        assert!(!saved.built_in);
        assert_eq!(store.all().len(), 16);
        assert_eq!(store.find(&saved.id).focus, "只看风险和待办");

        copy = store.find(&saved.id);
        copy.name = "改名后的周会".into();
        store.upsert(copy).unwrap();
        assert_eq!(store.all().len(), 16);
        assert_eq!(store.find(&saved.id).name, "改名后的周会");

        assert!(store.remove(&saved.id).unwrap());
        assert_eq!(store.all().len(), 15);
        assert_eq!(store.find(&saved.id).id, DEFAULT_ID);
    }

    #[test]
    fn bundled_template_keys_are_unique() {
        for template in builtin() {
            let mut keys: Vec<&str> = template
                .sections
                .iter()
                .map(|section| section.key.as_str())
                .collect();
            keys.sort_unstable();
            keys.dedup();
            assert_eq!(
                keys.len(),
                template.sections.len(),
                "{} 的 key 有重复",
                template.id
            );
        }
    }
}
