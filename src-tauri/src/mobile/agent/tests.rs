use super::*;
use std::sync::atomic::Ordering;

fn fixture() -> (tempfile::TempDir, Store, String, AgentHubManager) {
    let dir = tempfile::tempdir().unwrap();
    let db = Store::open_at(dir.path().join("state")).unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir(&project).unwrap();
    let p = store::upsert_project(&db, project.to_str().unwrap(), Some("测试"), None).unwrap();
    let c = create(&db, &json!({"projectId":p.id,"title":"测试对话"})).unwrap();
    (
        dir,
        db,
        c["id"].as_str().unwrap().into(),
        AgentHubManager::default(),
    )
}

#[test]
fn timeline_projects_only_safe_fields_and_tracks_plan_revision() {
    let (_dir, db, id, manager) = fixture();
    let user = store::append_message(
        &db,
        &id,
        "user",
        None,
        None,
        Some("r"),
        "约束",
        "text",
        json!({}),
    )
    .unwrap();
    for event in ["tool.started", "tool.completed"] {
        store::append_event(&db,&id,Some("r"),None,event,json!({
            "toolId":"x","name":"AskUserQuestion","detail":{
                "input":{"questions":[{"header":"颜色","is_multi_select":true,"options":[{"label":"红","recommended":true},{"text":"蓝"}]}],"command":"private-command"},
                "output":"private-output","summary":"颜色选项"
            }
        })).unwrap();
    }
    let plan = store::append_message(&db,&id,"assistant",Some("codex"),Some("codex"),Some("r"),"建议方案","plan",json!({
        "model":"m","thinking":"对比","nativeSessionId":"private-id","attachments":[{"name":"文档","path":"private-path"}]
    })).unwrap();
    let snapshot = chat(&db, &manager, &json!({"id":id})).unwrap();
    assert!(!snapshot.to_string().contains("private-"));
    let message = &snapshot["messages"][1];
    assert_eq!(message["model"], "m");
    assert_eq!(message["thinking"], "对比");
    let progress = &message["progress"];
    assert_eq!(progress["steps"].as_array().unwrap().len(), 1);
    assert_eq!(progress["steps"][0]["phase"], "completed");
    let question = &progress["questions"][0];
    assert_eq!(question["options"][1]["label"], "蓝");
    assert_eq!(question["options"][0]["recommended"], true);
    assert_eq!(question["multi"], true);
    let pin = json!({"id":id,"revision":snapshot["revision"],"action":"pinConstraint","messageId":user.id});
    actions::action(&db, &manager, &pin).unwrap();
    assert!(actions::action(&db, &manager, &pin).is_err());
    let snap = chat(&db, &manager, &json!({"id":id,"after":plan.seq})).unwrap();
    assert_eq!(snap["constraints"][0]["sourceMsgId"], user.id);
    assert_eq!(snap["messages"], json!([]));
    let approve =
        json!({"id":id,"revision":snap["revision"],"action":"approve","messageId":plan.id});
    let approved = actions::action(&db, &manager, &approve).unwrap();
    assert_eq!(approved["planVersion"], 1);
    assert_eq!(
        store::get_conversation(&db, &id)
            .unwrap()
            .accepted_plan_md
            .as_deref(),
        Some("建议方案")
    );
    store::append_message(
        &db,
        &id,
        "user",
        None,
        None,
        None,
        "换个方案",
        "text",
        json!({}),
    )
    .unwrap();
    let stale = json!({"id":id,"revision":store::get_conversation(&db,&id).unwrap().revision,"action":"approve","messageId":plan.id});
    assert!(actions::action(&db, &manager, &stale).is_err());
}

#[test]
fn cancel_only_affects_displayed_run() {
    let (_dir, db, id, manager) = fixture();
    let handle = agent_hub::ActiveRunHandle {
        run_id: "active".into(),
        conversation_id: id.clone(),
        workspace_lock_key: None,
        cancelled: Default::default(),
        pid: Default::default(),
    };
    manager.try_register_run(handle.clone()).unwrap();
    let cancel = |run: &str| {
        actions::action(
            &db,
            &manager,
            &json!({"action":"cancel","id":id,"runId":run}),
        )
    };
    assert!(cancel("old").is_err());
    assert!(!handle.cancelled.load(Ordering::SeqCst));
    cancel("active").unwrap();
    assert!(handle.cancelled.load(Ordering::SeqCst));
}

#[test]
fn preview_only_reads_referenced_project_images() {
    let (dir, db, id, _) = fixture();
    for name in ["outside.png", "project/inside.png", "project/other.png"] {
        std::fs::write(dir.path().join(name), b"\x89PNG\r\n\x1a\n").unwrap();
    }
    let m = store::append_message(
        &db,
        &id,
        "assistant",
        None,
        None,
        None,
        "![图](inside.png) ![越界](../outside.png) ![远程](https://example.invalid/a.png)",
        "text",
        json!({}),
    )
    .unwrap();
    let preview = |src: &str| files::image(&db, &json!({"id":id,"messageId":m.id,"source":src}));
    assert!(preview("inside.png").unwrap()["bytes"].is_string());
    for src in [
        "other.png",
        "../outside.png",
        "https://example.invalid/a.png",
    ] {
        assert!(preview(src).is_err());
    }
}

#[cfg(unix)]
#[test]
fn attachment_dir_does_not_follow_redirected_storage() {
    let (dir, db, id, _) = fixture();
    let outside = dir.path().join("other-conversation");
    std::fs::create_dir(&outside).unwrap();
    let base = db.root.join("attachments/agent-hub");
    std::fs::create_dir_all(&base).unwrap();
    std::os::unix::fs::symlink(&outside, base.join(&id)).unwrap();
    let file = json!({"name":"example.txt","bytes":"YWJj"});
    assert!(files::attachment(&db, &id, &file).is_err());
    assert_eq!(std::fs::read_dir(outside).unwrap().count(), 0);
}
