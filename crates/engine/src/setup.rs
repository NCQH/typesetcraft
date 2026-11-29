//! Installing a missing compiler (`typesetcraft-setup`) on a worker thread: the
//! `toolchain.setup.*` commands. The caller shows the plan from `toolchain.setup.status` and asks
//! the user before `toolchain.setup.install`, which needs `"confirmed": true`.

use typesetcraft_setup::{Component, Installed, Machine, Progress};

use super::*;

enum Message {
    Progress(Progress),
    Done(std::result::Result<Installed, String>),
}

pub(crate) struct SetupJob {
    component: Component,
    rx: Receiver<Message>,
    cancel: Arc<AtomicBool>,
    progress: Option<Progress>,
}

impl std::fmt::Debug for SetupJob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SetupJob").field("component", &self.component).field("progress", &self.progress).finish()
    }
}

impl Drop for SetupJob {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// Every component with where it is installed or what installing it would do.
pub(crate) fn status_json() -> Value {
    let rows: Vec<Value> = typesetcraft_setup::status(&Machine::detect()).iter().map(typesetcraft_setup::Status::to_json).collect();
    json!({ "components": rows })
}

impl Session {
    pub(crate) fn start_setup(&mut self, params: &Value) -> Result<Value> {
        let bad = |message: &str| EngineError::BadParams { cmd: "toolchain.setup.install".into(), message: message.into() };
        let id = string_param(params, "component")?;
        let component = Component::parse(&id).ok_or_else(|| bad("unknown component"))?;
        if params.get("confirmed") != Some(&Value::Bool(true)) {
            return Err(bad("the user has not confirmed the download"));
        }
        if self.setup_job.is_some() {
            return Err(EngineError::Io("another compiler install is running".into()));
        }
        if self.job.is_some() {
            return Err(EngineError::Io("wait until the build finishes".into()));
        }
        let plan = typesetcraft_setup::plan(component, &Machine::detect()).map_err(|error| EngineError::Io(error.to_string()))?;
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let worker_cancel = cancel.clone();
        std::thread::Builder::new()
            .name("typesetcraft-setup".into())
            .spawn(move || {
                let progress_tx = tx.clone();
                let result = typesetcraft_setup::install(&plan, &worker_cancel, &mut |progress| {
                    let _ = progress_tx.send(Message::Progress(progress));
                });
                let _ = tx.send(Message::Done(result.map_err(|error| error.to_string())));
            })
            .map_err(|error| EngineError::Io(error.to_string()))?;
        self.setup_job = Some(SetupJob { component, rx, cancel, progress: None });
        Ok(json!({ "running": true, "component": component.id() }))
    }

    /// The install's progress, or how it ended (once; later polls report nothing running).
    pub(crate) fn poll_setup(&mut self) -> Value {
        let Some(mut job) = self.setup_job.take() else { return json!({ "running": false }) };
        loop {
            match job.rx.try_recv() {
                Ok(Message::Progress(progress)) => job.progress = Some(progress),
                Ok(Message::Done(result)) => {
                    let component = job.component.id();
                    return match result {
                        Ok(installed) => {
                            // Detect again so the next build finds what was installed.
                            self.toolchain = None;
                            json!({
                                "running": false,
                                "component": component,
                                "installed": {
                                    "destination": installed.destination.display().to_string(),
                                    "version": installed.version_line,
                                },
                            })
                        }
                        Err(error) => json!({ "running": false, "component": component, "error": error }),
                    };
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    return json!({ "running": false, "component": job.component.id(), "error": "the install stopped unexpectedly" });
                }
            }
        }
        let value = match job.progress {
            Some(progress) => json!({
                "running": true,
                "component": job.component.id(),
                "stage": progress.stage.label(),
                "done": progress.done,
                "total": progress.total,
            }),
            None => json!({ "running": true, "component": job.component.id(), "stage": "Starting", "done": 0, "total": 0 }),
        };
        self.setup_job = Some(job);
        value
    }

    /// Stops the install. The worker removes its staging folder and leaves the destination as it
    /// was; nothing reports on it afterwards.
    pub(crate) fn cancel_setup(&mut self) -> Value {
        // Dropping the job sets its cancel flag.
        json!({ "cancelling": self.setup_job.take().is_some() })
    }

    pub fn setup_running(&self) -> bool {
        self.setup_job.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_needs_a_known_component_and_confirmation() {
        let mut session = Session::new();
        assert!(matches!(session.execute("toolchain.setup.install", &json!({ "component": "typst" })), Err(EngineError::BadParams { .. })));
        assert!(matches!(
            session.execute("toolchain.setup.install", &json!({ "component": "texlive", "confirmed": true })),
            Err(EngineError::BadParams { .. })
        ));
        assert_eq!(session.execute("toolchain.setup.poll", &json!({})).unwrap(), json!({ "running": false }));
        assert_eq!(session.execute("toolchain.setup.cancel", &json!({})).unwrap(), json!({ "cancelling": false }));
        let status = session.execute("toolchain.setup.status", &json!({})).unwrap();
        let ids: Vec<&str> = status["components"].as_array().unwrap().iter().filter_map(|row| row["component"].as_str()).collect();
        assert_eq!(ids, ["typst", "tinytex", "biber"]);
    }
}
