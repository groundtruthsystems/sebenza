//! Worktree status from the service's events.
//!
//! Only the session saved on a worktree's root tab counts: other tabs, subagents and
//! sessions Sebenza does not know are ignored. Whatever cannot be read is `unknown`.

use super::OpencodeClient;
use super::follow::{EventSink, follow};
use crate::services::project_manager::{ProjectApp, ProjectManager};
use common::domain::model::{AgentLifecycle, ManagedWorktreeRuntimeState};
use common::services::agent_registry::HOST_RUNTIME;
use common::services::opencode_conversation_service::root_session_id;
use common::services::opencode_service::SessionActivity;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub(crate) fn spawn(manager: Arc<ProjectManager>, client: Arc<OpencodeClient>) {
    let sink = Arc::new(StatusSink {
        manager,
        client: client.clone(),
        read: Mutex::default(),
        failed: Mutex::default(),
    });
    tokio::spawn(follow(client, sink));
}

struct StatusSink {
    manager: Arc<ProjectManager>,
    client: Arc<OpencodeClient>,
    /// Worktree → the session its status was last read for, on this connection.
    read: Mutex<HashMap<String, String>>,
    /// Session → the error its last turn ended with, until it starts another. The service
    /// calls such a session merely inactive, so a reread must not lose it.
    failed: Mutex<HashMap<String, String>>,
}

/// An open host worktree whose root tab has a saved OpenCode session.
struct Followed {
    app: Arc<ProjectApp>,
    worktree_id: String,
    session: String,
    lifecycle: AgentLifecycle,
}

fn uses_service(state: &ManagedWorktreeRuntimeState) -> bool {
    state.agent_name.as_deref() == Some("opencode")
        && state.agent.runtime == HOST_RUNTIME
        && state.session.exists
}

impl StatusSink {
    fn followed(&self) -> Vec<Followed> {
        let mut out = Vec::new();
        for app in self.manager.list() {
            let states = app.runtime.lock().unwrap().list_worktrees();
            for state in states.iter().filter(|s| uses_service(s)) {
                if let Some(session) = root_session_id(&state.tabs) {
                    out.push(Followed {
                        app: app.clone(),
                        worktree_id: state.worktree_id.clone(),
                        session: session.to_string(),
                        lifecycle: state.agent.lifecycle,
                    });
                }
            }
        }
        out
    }

    fn set(&self, to: &Followed, lifecycle: AgentLifecycle, error: Option<String>) {
        to.app
            .runtime
            .lock()
            .unwrap()
            .set_opencode_status(&to.worktree_id, lifecycle, error);
    }

    /// Ask the service what this session is doing now.
    async fn reread(&self, to: &Followed) {
        let activity = self.client.activity_of(&to.session).await;
        let error = self.failed.lock().unwrap().get(&to.session).cloned();
        let (lifecycle, error) = match (activity, error) {
            (Err(_), _) => {
                self.read.lock().unwrap().remove(&to.worktree_id);
                (AgentLifecycle::Unknown, None)
            }
            (Ok(SessionActivity::Running), _) => (AgentLifecycle::Running, None),
            (Ok(SessionActivity::AwaitingPermission), _) => {
                (AgentLifecycle::AwaitingPermission, None)
            }
            (Ok(SessionActivity::Inactive), Some(e)) => (AgentLifecycle::Error, Some(e)),
            (Ok(SessionActivity::Inactive), None) => (AgentLifecycle::Idle, None),
        };
        if lifecycle != to.lifecycle {
            self.set(to, lifecycle, error);
        }
    }

    /// Reread what `needed` picks, remembering what was read.
    async fn reread_where(&self, needed: impl Fn(&Followed, Option<&String>) -> bool + Send) {
        for to in self.followed() {
            let due = {
                let mut read = self.read.lock().unwrap();
                let due = needed(&to, read.get(&to.worktree_id));
                if due {
                    read.insert(to.worktree_id.clone(), to.session.clone());
                }
                due
            };
            if due {
                self.reread(&to).await;
            }
        }
    }
}

impl EventSink for StatusSink {
    fn wanted(&self) -> bool {
        self.manager.list().iter().any(|app| {
            let states = app.runtime.lock().unwrap().list_worktrees();
            states.iter().any(uses_service)
        })
    }

    async fn connected(&self) {
        self.reread_where(|_, _| true).await;
    }

    async fn event(&self, event: Value) {
        let Some(session) = event["data"]["sessionID"].as_str() else {
            return;
        };
        let (lifecycle, error) = match event["type"].as_str().unwrap_or_default() {
            "session.execution.started" | "permission.replied" => (AgentLifecycle::Running, None),
            "permission.asked" => (AgentLifecycle::AwaitingPermission, None),
            "session.execution.succeeded" | "session.execution.interrupted" => {
                (AgentLifecycle::Idle, None)
            }
            "session.execution.failed" => {
                let message = event["data"]["error"]["message"].as_str();
                let message = message.unwrap_or("OpenCode's turn failed");
                let message: String = self.client.redact(message).chars().take(400).collect();
                (AgentLifecycle::Error, Some(message))
            }
            _ => return,
        };
        let followed = self.followed();
        let mine: Vec<_> = followed.iter().filter(|f| f.session == session).collect();
        if mine.is_empty() {
            return;
        }
        let mut failed = self.failed.lock().unwrap();
        match &error {
            Some(message) => failed.insert(session.to_string(), message.clone()),
            None => failed.remove(session),
        };
        drop(failed);
        for to in mine {
            self.set(to, lifecycle, error.clone());
        }
    }

    /// Worktrees that were opened, or whose root session changed, since the last look; and
    /// sessions a chat turn just ended on, whose last event may have been missed.
    async fn tick(&self) {
        let asked = self.client.take_rereads();
        self.reread_where(|to, read| {
            to.lifecycle == AgentLifecycle::Unknown
                || read != Some(&to.session)
                || asked.contains(&to.session)
        })
        .await;
    }

    fn lost(&self) {
        self.read.lock().unwrap().clear();
        for to in self.followed() {
            if to.lifecycle != AgentLifecycle::Unknown {
                self.set(&to, AgentLifecycle::Unknown, None);
            }
        }
    }
}
