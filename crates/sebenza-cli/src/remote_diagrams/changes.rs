//! The remote commands that change something.

use anyhow::{Context, Result, anyhow};
use serde_json::{Value, json};

use super::lock_tokens::SavedLock;
use super::{Session, holder_line, line, lock_line};
use crate::diagram_library::code;
use crate::diagrams::{PutArgs, is_sensitive, put_body};
use crate::http::{ApiFailure, RemoteAuth};

/// Where a new diagram goes: the bucket's name, and the tag that proves it
/// is the one the user was shown.
struct Destination {
    bucket: String,
    space: String,
}

impl Session<'_> {
    pub(super) async fn put(&mut self, put: &PutArgs) -> Result<()> {
        let mut body = put_body(put)?;
        let operator = self.tokens.operator_or_control()?;
        let Some(id) = put.id.as_deref() else {
            return self
                .create(&mut body, put.confirm_sensitive, &operator)
                .await;
        };
        let held = self.held(id)?;
        let updated = self
            .update(
                id,
                &mut body,
                put.confirm_sensitive,
                &operator,
                held.as_ref(),
            )
            .await;
        match (updated, held) {
            (Err(e), Some(held)) if code(&e) == Some("diagram_not_found") => {
                self.push_as_new(&held, &mut body, put.confirm_sensitive, &operator)
                    .await
            }
            (updated, _) => {
                let revision = line(&updated?["revision"]);
                writeln!(
                    self.out,
                    "Saved remote diagram {id} at revision {revision}."
                )?;
                writeln!(self.out, "You still hold its lock.")?;
                Ok(())
            }
        }
    }

    async fn update(
        &mut self,
        id: &str,
        body: &mut Value,
        confirm: bool,
        operator: &str,
        held: Option<&SavedLock>,
    ) -> Result<Value> {
        let auth = RemoteAuth {
            operator,
            lock: held.map(|held| held.token.as_str()),
        };
        match self.http.remote_update(id, body, auth).await {
            Err(e) if confirm && is_sensitive(&e) => {
                self.keep_sensitive(body, &e)?;
                self.http.remote_update(id, body, auth).await
            }
            other => other,
        }
    }

    async fn create(&mut self, body: &mut Value, confirm: bool, operator: &str) -> Result<()> {
        let to = self.destination().await?;
        writeln!(self.out, "Saving a new diagram to bucket {}.", to.bucket)?;
        let saved = self.post(body, &to.space, confirm, operator).await?;
        let (id, revision) = (line(&saved["id"]), line(&saved["revision"]));
        writeln!(
            self.out,
            "Saved remote diagram {id} at revision {revision}, unlocked."
        )?;
        Ok(())
    }

    async fn post(
        &mut self,
        body: &mut Value,
        space: &str,
        confirm: bool,
        operator: &str,
    ) -> Result<Value> {
        match self.http.remote_create(body, space, operator).await {
            Err(e) if confirm && is_sensitive(&e) => {
                self.keep_sensitive(body, &e)?;
                self.http.remote_create(body, space, operator).await
            }
            other => other,
        }
    }

    /// Save edits to a diagram that was deleted meanwhile as a new one, in
    /// the space the old one was locked in.
    async fn push_as_new(
        &mut self,
        held: &SavedLock,
        body: &mut Value,
        confirm: bool,
        operator: &str,
    ) -> Result<()> {
        if let Some(fields) = body.as_object_mut() {
            fields.remove("expectedRevision");
        }
        let old = &held.diagram_id;
        let saved = self.post(body, held.space(), confirm, operator).await;
        if let Err(e) = saved {
            let (what, file) = (
                "Your edits were not saved as a new one.",
                "Your file is unchanged.",
            );
            writeln!(self.err, "Remote diagram {old} was deleted. {what} {file}")?;
            return Err(e);
        }
        let saved = saved?;
        let (id, revision) = (line(&saved["id"]), line(&saved["revision"]));
        writeln!(
            self.out,
            "Remote diagram {old} was deleted by someone else.\n\
             Your edits were saved as new remote diagram {id} at revision {revision}, unlocked.\n\
             To go on editing: sebenza-cli diagrams lock {id}, then put with --id {id}."
        )?;
        self.forget(old)
    }

    pub(super) async fn copy(&mut self, id: &str, confirm: bool) -> Result<()> {
        let operator = self.tokens.operator_or_control()?;
        let to = self.destination().await?;
        writeln!(self.out, "Copying diagram {id} to bucket {}.", to.bucket)?;
        let mut body = json!({ "id": id });
        let copied = match self.http.remote_copy(&body, &to.space, &operator).await {
            Err(e) if confirm && is_sensitive(&e) => {
                self.keep_sensitive(&mut body, &e)?;
                self.http.remote_copy(&body, &to.space, &operator).await
            }
            other => other,
        }?;
        let new = line(&copied["id"]);
        writeln!(
            self.out,
            "Copied as remote diagram {new}. The local one stays."
        )?;
        Ok(())
    }

    fn keep_sensitive(&mut self, body: &mut Value, refusal: &anyhow::Error) -> Result<()> {
        writeln!(self.err, "warning: {refusal}; resending it confirmed")?;
        body["confirmSensitive"] = json!(true);
        Ok(())
    }

    async fn destination(&self) -> Result<Destination> {
        let status = self.http.remote_status().await?;
        match status["space"].as_str() {
            Some(space) => Ok(Destination {
                bucket: line(&status["bucket"]),
                space: space.to_string(),
            }),
            None => {
                let (message, reason) = (line(&status["message"]), line(&status["reason"]));
                Err(anyhow!("{message} [{reason}]"))
            }
        }
    }

    pub(super) async fn delete(&mut self, id: &str, revision: &str, yes: bool) -> Result<()> {
        let operator = self.tokens.operator_or_control()?;
        let held = self.held(id)?;
        let question = format!("Delete remote diagram {id} for everyone?");
        if !yes && !(self.confirm)(&question) {
            return Err(anyhow!("nothing was deleted"));
        }
        let auth = RemoteAuth {
            operator: &operator,
            lock: held.as_ref().map(|held| held.token.as_str()),
        };
        let answer = self.http.remote_delete(id, revision, auth).await?;
        match answer["result"].as_str() {
            Some("deleted") => writeln!(self.out, "Deleted remote diagram {id}.")?,
            // Someone else may have deleted it.
            _ => writeln!(self.out, "Remote diagram {id} no longer exists.")?,
        }
        self.forget(id)
    }

    pub(super) async fn lock(&mut self, id: &str) -> Result<()> {
        let operator = self.tokens.operator_or_control()?;
        let auth = RemoteAuth {
            operator: &operator,
            lock: None,
        };
        let acquired = match self.http.remote_lock(id, auth).await {
            Err(e) if self.is_own_lock(id, &e) => {
                writeln!(
                    self.out,
                    "You already hold the lock on remote diagram {id}."
                )?;
                return Ok(());
            }
            other => other?,
        };
        let field = |key: &str| acquired[key].as_str().context("the daemon sent no lock");
        let lock = SavedLock::new(id, field("lockId")?, field("token")?);
        if let Err(e) = self.locks.save(&lock) {
            return self.give_back(&lock, &operator, &e).await;
        }
        writeln!(self.out, "Locked remote diagram {id}. Release it with:")?;
        writeln!(self.out, "  sebenza-cli diagrams unlock {id}")?;
        Ok(())
    }

    /// Whether `refusal` says that the lock is held, by this machine.
    fn is_own_lock(&self, id: &str, refusal: &anyhow::Error) -> bool {
        let failure = refusal.downcast_ref::<ApiFailure>();
        failure.is_some_and(|f| {
            f.code() == Some("diagram_locked") && self.holds(id, &f.body["lockId"])
        })
    }

    /// Release a lock whose token could not be kept: no later command could.
    async fn give_back(
        &mut self,
        lock: &SavedLock,
        operator: &str,
        problem: &std::io::Error,
    ) -> Result<()> {
        let auth = RemoteAuth {
            operator,
            lock: Some(&lock.token),
        };
        let id = &lock.diagram_id;
        let what = format!("the lock could not be kept on this machine ({problem})");
        match self.http.remote_release(id, auth).await {
            Ok(()) => Err(anyhow!("{what}, so it was released again")),
            Err(e) => {
                writeln!(
                    self.err,
                    "{what}, and releasing it failed too; remove it with \
                     `sebenza-cli diagrams force-unlock {id}`."
                )?;
                Err(e)
            }
        }
    }

    pub(super) async fn unlock(&mut self, id: &str) -> Result<()> {
        let operator = self.tokens.operator_or_control()?;
        let held = self.held(id)?;
        let auth = RemoteAuth {
            operator: &operator,
            lock: held.as_ref().map(|held| held.token.as_str()),
        };
        self.http.remote_release(id, auth).await?;
        writeln!(self.out, "Unlocked remote diagram {id}.")?;
        self.forget(id)
    }

    pub(super) async fn force_unlock(&mut self, id: &str) -> Result<()> {
        let operator = self.tokens.operator_or_control()?;
        let d = self.http.remote_diagram(id).await?;
        let Some(lock) = lock_line(&d) else {
            writeln!(self.out, "Remote diagram {id} is not locked.")?;
            return Ok(());
        };
        writeln!(self.out, "Remote diagram {id}: {lock}.")?;
        let question = "Remove this lock? Its holder can then no longer save their edits.";
        if !(self.confirm)(question) {
            return Err(anyhow!("the lock was left in place"));
        }
        // Exactly the lock that was shown; the daemon refuses any other.
        let shown = match d["lockId"].as_str() {
            Some(lock_id) => json!({ "lockId": lock_id }),
            None => json!({ "lockVersion": d["lockVersion"] }),
        };
        let auth = RemoteAuth {
            operator: &operator,
            lock: None,
        };
        self.http.remote_force_unlock(id, &shown, auth).await?;
        writeln!(self.out, "Removed the lock on remote diagram {id}.")?;
        Ok(())
    }

    /// The lock this machine saved for `id`.
    fn held(&self, id: &str) -> Result<Option<SavedLock>> {
        self.locks.read(id).map_err(|reason| {
            anyhow!(
                "the saved lock of diagram {id} {reason}; remove the lock with \
                 `sebenza-cli diagrams force-unlock {id}`, then lock it again"
            )
        })
    }

    /// Drop the token of a lock that is gone. A leftover is harmless, so a
    /// failure is only a warning.
    fn forget(&mut self, id: &str) -> Result<()> {
        if let Err(e) = self.locks.remove(id) {
            writeln!(self.err, "warning: the old lock token was not removed: {e}")?;
        }
        Ok(())
    }
}

/// What to do about a refusal that only remote diagrams have.
pub(super) fn hint(code: &str, e: &anyhow::Error) -> Option<String> {
    let body = &e.downcast_ref::<ApiFailure>()?.body;
    Some(match code {
        "diagram_locked" => format!(
            "It is locked by {}. If that lock was left behind, use `force-unlock`.",
            holder_line(body)
        ),
        "lock_required" => "Lock it first with `sebenza-cli diagrams lock <id>`.".into(),
        "lock_lost" => "Your lock is gone, and nothing was changed. Lock the diagram again, or \
                        save your file as a new diagram by leaving out --id."
            .into(),
        "lock_changed" => "Nothing was removed. Run `force-unlock` again to see the lock it has \
                           now."
            .into(),
        "lock_malformed" => "Clear the damaged lock with `force-unlock`.".into(),
        "remote_outcome_unknown" => "It may or may not have happened. Look with `list --remote` \
                                     or `get <id> --remote` before you try again."
            .into(),
        "remote_space_changed" => "Check the bucket with `sebenza-cli diagrams status`.".into(),
        _ => return None,
    })
}
