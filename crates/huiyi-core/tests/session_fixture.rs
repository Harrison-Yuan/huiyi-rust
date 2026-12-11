//! Golden fixture：一份来自 C# 版（Cicada 格式）的 `session.json`，
//! 验证字段名、可选字段、时间格式与重新序列化后不丢字段。
//!
//! 做法是「读进来 → 写出去 → 与原文逐字段比较」，所以以后谁改了字段名或
//! 漏了 `skip_serializing_if`，这里会直接失败。

use huiyi_core::session::SessionStore;
use serde_json::Value;

const FIXTURE: &str = include_str!("fixtures/session.json");

fn write_fixture(dir: &std::path::Path) -> String {
    let original: Value = serde_json::from_str(FIXTURE).expect("fixture 必须是合法 JSON");
    let id = original["id"].as_str().expect("fixture 缺少 id").to_string();
    let folder = dir.join(&id);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("session.json"), FIXTURE).unwrap();
    id
}

#[test]
fn fixture_loads_with_every_documented_field() {
    let dir = tempfile::tempdir().unwrap();
    let id = write_fixture(dir.path());
    let store = SessionStore::open(dir.path()).unwrap();

    let session = store.get(&id).expect("应该能读到 fixture");
    assert_eq!(session.title, "会议 12月8日 14:30");
    assert_eq!(session.duration_seconds(), 2100.0);
    assert_eq!(session.starred_count(), 1);
    assert!(session.has_audio);

    // 逐字稿：原文、译文、声纹、词库纠正、标星。
    assert_eq!(session.lines.len(), 3);
    let second = &session.lines[1];
    assert_eq!(second.speaker, "me");
    assert_eq!(second.src, "灰度先发百分之五");
    assert_eq!(second.dst.as_deref(), Some("Start with a 5% canary release."));
    assert_eq!(second.voice, Some(1));
    assert_eq!(second.end, Some(8.42));
    assert_eq!(second.starred, Some(true));
    let fixes = second.fixes.as_ref().expect("应该有词库纠正记录");
    assert_eq!(fixes[0].from, "灰色");
    assert_eq!(fixes[0].to, "灰度");
    // 没有译文的那一行不该凭空出现 dst。
    assert_eq!(session.lines[2].dst, None);

    // 纪要：主题（含鱼骨图）、结论、待办、术语、模板小节。
    let notes = session.notes.as_ref().expect("fixture 带纪要");
    assert_eq!(notes.title.as_deref(), Some("发布计划评审"));
    assert!(notes.r#final);
    assert_eq!(notes.covered, 3);
    assert_eq!(notes.topics.len(), 1);
    let topic = &notes.topics[0];
    assert_eq!(topic.start, 1.2);
    assert_eq!(topic.points, vec!["5% 灰度", "两天后放量"]);
    let fishbone = topic.fishbone.as_ref().expect("主题带鱼骨图");
    assert_eq!(fishbone.branches[0].label, "风险");
    assert_eq!(fishbone.branches[0].t, Some(3.4));
    assert_eq!(topic.point_times.as_ref().unwrap()[1], Some(7.25));
    assert_eq!(notes.todos[0].owner.as_deref(), Some("小王"));
    assert_eq!(notes.todos[0].done, Some(true));
    assert_eq!(notes.terms[0].heard, vec!["灰色"]);
    let sections = notes.sections.as_ref().expect("fixture 带模板小节");
    assert_eq!(sections[0].key, "risk");
    assert_eq!(sections[0].items[0].text, "回滚脚本未演练");

    // 发言人、笔记与截图。
    assert_eq!(
        session
            .voice_names
            .as_ref()
            .unwrap()
            .get("0")
            .map(String::as_str),
        Some("李工")
    );
    assert_eq!(
        session
            .voice_guesses
            .as_ref()
            .unwrap()
            .get("0")
            .map(|guess| guess.evidence.as_str()),
        Some("开场自我介绍")
    );
    assert_eq!(session.user_notes.as_deref(), Some("记得同步给 QA"));
    let vector = &session.voice_vectors.as_ref().unwrap()["0"];
    assert_eq!(vector, &vec![0.125, -0.5, 0.75]);
    let snapshots = session.snapshots.as_ref().expect("fixture 带截图");
    assert_eq!(snapshots[0].file_name, "snapshots/1765176012345.png");
    assert_eq!(snapshots[0].caption.as_deref(), Some("发布排期"));

    // 用户改过标题，标题优先于纪要名。
    assert_eq!(session.display_title(), "会议 12月8日 14:30");
}

#[test]
fn fixture_survives_a_save_and_reload_without_losing_fields() {
    let dir = tempfile::tempdir().unwrap();
    let id = write_fixture(dir.path());
    let store = SessionStore::open(dir.path()).unwrap();
    let session = store.get(&id).unwrap().clone();

    // 写回（走和会议结束时同一条路径），再读回来。
    store.save(&session).unwrap();
    let reopened = SessionStore::open(dir.path()).unwrap();
    let reloaded = reopened.get(&id).expect("写回后仍应能读到");

    let before: Value = serde_json::from_str(FIXTURE).unwrap();
    let after: Value = serde_json::to_value(reloaded).unwrap();
    assert_eq!(
        before, after,
        "重新序列化后字段不一致：说明某个字段名或可选字段处理错了"
    );
}

#[test]
fn summary_of_the_fixture_is_ui_ready() {
    let dir = tempfile::tempdir().unwrap();
    let id = write_fixture(dir.path());
    let store = SessionStore::open(dir.path()).unwrap();
    let summary = store
        .summaries()
        .into_iter()
        .find(|summary| summary.id == id)
        .unwrap();
    assert_eq!(summary.line_count, 3);
    assert_eq!(summary.starred_count, 1);
    assert!(summary.has_notes);
    assert_eq!(summary.duration_seconds, 2100.0);
}
