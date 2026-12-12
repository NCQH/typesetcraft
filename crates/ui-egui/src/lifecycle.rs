//! Project/quit lifecycle: releasing the current session, preserving buffers behind a
//! confirmation, and the single place that says when another lifecycle request must wait.

use super::*;

impl TypesetCraftApp {
    /// A modal decision or an approved quit owns the window; other requests wait.
    pub(crate) fn lifecycle_blocked(&self) -> bool {
        self.pending.is_some() || self.quit_approved
    }

    pub(crate) fn request_release(&mut self, ctx: &egui::Context, release: Release) {
        if self.lifecycle_blocked() {
            return;
        }
        if matches!(release, Release::Dashboard) {
            self.finish_release(ctx, release, false);
            return;
        }
        if let Release::Open { root, main } = &release
            && self.resume_project(root, main.as_deref())
        {
            return;
        }
        if let Release::Open { root, main: None } = &release {
            let remembered = root
                .canonicalize()
                .ok()
                .and_then(|canonical| self.store.as_ref()?.list().iter().find(|record| record.root == canonical)?.main.clone())
                .filter(|main| typesetcraft_project::Project::open_with_main(root, Some(main)).is_ok());
            match typesetcraft_project::Project::open_with_main(root, remembered.as_deref()) {
                Err(typesetcraft_project::ProjectError::AmbiguousMain(_)) => {
                    match typesetcraft_project::main_candidates(root) {
                        Ok(files) if files.is_empty() => {
                            self.notify_error(i18n::t("The main candidates changed; open the project again."));
                        }
                        Ok(files) => {
                            self.dialogs.open(dialogs::AppDialog::MainResolver {
                                root: root.clone(),
                                candidates: files.into_iter().map(|file| PathBuf::from(file.relative)).collect(),
                                reset: false,
                            });
                        }
                        Err(error) => self.notify_error(error.to_string()),
                    }
                    return;
                }
                Err(error) => {
                    self.notify_error(error.to_string());
                    return;
                }
                Ok(_) => {}
            }
        }
        let dirty = match release {
            Release::CloseTab(index) => self.session.document(index).is_some_and(|document| document.dirty),
            _ => self.any_dirty(),
        };
        if dirty {
            self.confirm(ctx, Confirmation::Release(release));
        } else {
            self.finish_release(ctx, release, false);
        }
    }

    pub(crate) fn request_main_reset(&mut self, ctx: &egui::Context, root: PathBuf, main: PathBuf) {
        if self.lifecycle_blocked() {
            return;
        }
        match root.canonicalize() {
            Ok(root) => {
                self.main_reset_pending = Some(root.clone());
                self.request_release(ctx, Release::Open { root, main: Some(main) });
            }
            Err(error) => self.notify_error(error.to_string()),
        }
    }

    pub(crate) fn finish_release(&mut self, ctx: &egui::Context, release: Release, discard: bool) {
        match release {
            Release::Open { root, main } => {
                if self.open_project(root, main, discard) && self.session.pending_recovery_count() > 0 {
                    self.confirm(ctx, Confirmation::RecoverDrafts);
                }
            }
            Release::NewProject(root, template_kind) => {
                let name = template_kind.file();
                let main = root.join(name);
                let create = (|| -> std::io::Result<()> {
                    let retry_owned = self.new_project_draft.as_ref().is_some_and(|draft| draft.owns_unfinished(&root));
                    if !retry_owned && (self.new_project_draft.is_some() || !root.exists()) {
                        std::fs::create_dir(&root)?;
                        if let Some(draft) = self.new_project_draft.as_mut() {
                            // Drop the folder we just made rather than orphaning it unowned.
                            let Ok(handle) = same_file::Handle::from_path(&root) else {
                                let _ = std::fs::remove_dir(&root);
                                return Err(std::io::Error::other(i18n::t("could not identify the new project folder")));
                            };
                            draft.unfinished = Some((root.clone(), std::sync::Arc::new(handle)));
                        }
                    }
                    if main.exists() {
                        return Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, format!("{} already exists", main.display())));
                    }
                    let mut staged = tempfile::Builder::new()
                        .prefix(".typesetcraft-stage-")
                        .suffix(if name.ends_with(".typ") { ".typ" } else { ".tex" })
                        .tempfile_in(&root)?;
                    staged.write_all(template_kind.content().as_bytes())?;
                    staged.as_file().sync_all()?;
                    let project = typesetcraft_project::Project::open_with_main(&root, Some(staged.path()))
                        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error.to_string()))?;
                    if project.files().len() >= 4000 {
                        return Err(std::io::Error::other("new main would exceed the project scan file limit"));
                    }
                    staged.persist_noclobber(&main).map_err(|error| error.error)?;
                    // Multi-file templates: stage and no-clobber every extra file; if one fails,
                    // remove what this attempt already wrote instead of leaving a partial project.
                    let mut written = vec![main.clone()];
                    let write_extra = |(relative, body): &(&'static str, &'static str)| -> std::io::Result<std::path::PathBuf> {
                        let relative = std::path::Path::new(relative);
                        if relative.components().any(|part| !matches!(part, std::path::Component::Normal(_))) {
                            return Err(std::io::Error::other("template file path is not project-relative"));
                        }
                        let path = root.join(relative);
                        let parent = path.parent().unwrap_or(&root);
                        std::fs::create_dir_all(parent)?;
                        let mut staged = tempfile::Builder::new().prefix(".typesetcraft-stage-").suffix(".tex").tempfile_in(parent)?;
                        staged.write_all(body.as_bytes())?;
                        staged.as_file().sync_all()?;
                        staged.persist_noclobber(&path).map_err(|error| error.error)?;
                        Ok(path)
                    };
                    for file in template_kind.files() {
                        match write_extra(file) {
                            Ok(path) => written.push(path),
                            Err(error) => {
                                for path in written {
                                    let _ = std::fs::remove_file(path);
                                }
                                return Err(error);
                            }
                        }
                    }
                    Ok(())
                })();
                match create {
                    Ok(()) => {
                        // Save the old project before its stale snapshot is cleared.
                        self.checkpoint_workspace(true);
                        if let (Some(dir), Ok(canonical)) = (&self.workspace_dir, root.canonicalize()) {
                            workspace::forget(dir, &canonical, Path::new(name));
                        }
                        if self.open_project(root, Some(PathBuf::from(name)), discard) {
                            self.new_project_draft = None;
                            if self.session.pending_recovery_count() > 0 {
                                self.confirm(ctx, Confirmation::RecoverDrafts);
                            }
                        } else {
                            // Publication committed. Never unlink a path another process may have replaced.
                            // Its folder is no longer a reusable draft.
                            self.new_project_draft = None;
                            let error = self.toast.as_ref().map(|toast| toast.message.clone()).unwrap_or_default();
                            self.notify_error(i18n::tf(
                                "Created {path}, but could not open it: {error}. The file was preserved.",
                                &[("path", &main.display().to_string()), ("error", &error)],
                            ));
                        }
                    }
                    Err(error) => {
                        let message = i18n::tf("Could not create the project: {error}", &[("error", &error.to_string())]);
                        self.notify_error(message.clone());
                        self.reopen_new_project_draft(Some(message));
                    }
                }
            }
            Release::CloseTab(index) => {
                let was_active = self.session.active_index() == Some(index);
                let path = self.session.document(index).map(|document| document.path.clone());
                match self.session.execute("file.close", &serde_json::json!({ "index": index, "discard": discard })) {
                    Err(error) => self.notify_error(error.to_string()),
                    Ok(_) => {
                        // A discarded buffer must not stay excluded if it is opened again.
                        if let Some(path) = path {
                            self.recovery_autosave.remove(&path);
                        }
                        if was_active {
                            self.activate_document();
                        }
                    }
                }
            }
            Release::Dashboard => self.enter_dashboard(),
            Release::Quit => {
                self.checkpoint_workspace(true);
                if let Err(error) = self.session.execute("recovery.finish", &serde_json::json!({ "discard": discard })) {
                    self.notify_error(error.to_string());
                    return;
                }
                self.quit_approved = true;
                if self.session.has_build_worker() {
                    self.cancel_build();
                }
                self.finish_quit(ctx);
            }
        }
    }

    pub(crate) fn finish_quit(&self, ctx: &egui::Context) {
        if self.quit_approved && !self.session.has_build_worker() && !ctx.input(|input| input.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}
