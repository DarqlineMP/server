//! The life of the resources: start and stop, the cleanup of what a stopped resource owned, timers, storage replies
//! and the counts the operator and the tests read.

use super::*;

impl ResourceHost {
    pub fn new() -> ResourceHost {
        ResourceHost {
            registries: Rc::new(RefCell::new(Registries::default())),
            dispatch: dispatch::new_shared(),
            resources: Vec::new(),
            next_id: 0,
            client_store: ClientFileStore::default(),
            next_generation: 1,
            auth_resource: None,
            storage: None,
        }
    }

    /// Gives the resources with `[storage]` their namespaces; without it they do not start. Set once, before they start.
    pub fn set_storage(&mut self, storage: Storage) {
        self.storage = Some(storage);
    }

    /// Gives the resources the server's secret primitives (`dlmp.hash_password`, `dlmp.seal` and the rest).
    pub fn set_secrets(&mut self, secrets: crate::secrets::Secrets) {
        self.registries.borrow_mut().secrets = Some(Arc::new(secrets));
    }

    /// Calls back the resources whose password jobs are done: the hash or nil, or whether the password matched.
    pub fn deliver_secrets(&mut self, done: Vec<crate::secrets::Done>) {
        for done in done {
            let call = {
                let mut reg = self.registries.borrow_mut();
                let at = reg.secret_calls.iter().position(|c| c.ticket == done.ticket());
                at.map(|i| reg.secret_calls.remove(i))
            };
            let Some(call) = call else { continue };
            let Some(entry) = self.entry_of(call.resource) else {
                continue;
            };
            set_context(&entry.lua, None, None);
            let guard = entry.watchdog.arm();
            let result = match done {
                crate::secrets::Done::Hashed { hash, .. } => call.callback.call::<()>(hash),
                crate::secrets::Done::Verified { matches, .. } => call.callback.call::<()>(matches),
            };
            drop(guard);
            if let Some(entry) = self.entry_of(call.resource) {
                if let Err(e) = result {
                    warn!(target: SCRIPT_ERRORS, "resource '{}': password callback error: {e}", entry.name);
                }
                clear_context(&entry.lua);
            }
        }
    }

    /// Names the resource that decides who gets in; None lets everyone in. Set once, before the resources start.
    pub fn set_auth_resource(&mut self, name: Option<String>) {
        self.auth_resource = name;
    }

    /// Whether the configured auth resource runs; false in guest mode, where nothing has to.
    pub fn auth_running(&self) -> bool {
        self.auth_resource_id().is_some()
    }

    pub(super) fn auth_resource_id(&self) -> Option<ResourceId> {
        self.auth_resource.as_deref().and_then(|name| self.resource_id(name))
    }

    /// The client files the HTTP endpoint serves; the host keeps it in step with the running resources.
    pub fn client_store(&self) -> ClientFileStore {
        self.client_store.clone()
    }

    fn take_generation(&mut self) -> u32 {
        let generation = self.next_generation;
        self.next_generation = self.next_generation.checked_add(1).unwrap_or(1);
        generation
    }

    /// Runs `f` with `api` installed as the bindings' facade and returns the `Send`s produced; the caller delivers them after
    /// the borrow ends. Without it, dlmp actions raise "no dispatch context".
    pub fn with_api<R>(&mut self, api: &mut ServerApi<'_>, f: impl FnOnce(&mut Self) -> R) -> (R, Vec<Send>) {
        let ctx = self.dispatch.clone();
        // The callbacks' changes share one streaming pass, run after the last of them.
        api.begin_stream_batch();
        let guard = dispatch::install(&ctx, api);
        let result = f(self);
        drop(guard);
        let mut sends = std::mem::take(&mut self.dispatch.borrow_mut().sends);
        let streamed = api.end_stream_batch();
        if sends.is_empty() {
            sends = streamed;
        } else {
            sends.extend(streamed);
        }
        (result, sends)
    }

    /// Starts a resource from disk. Fail-closed: a manifest, load or `resource_start` error rolls back every registration
    /// and returns the error.
    pub fn start_resource_from_dir(&mut self, dir: &Path) -> Result<ResourceId, ResourceError> {
        let prepared = Self::prepare(dir, self.storage_backend())?;
        self.start_prepared(prepared)
    }

    /// The backend whose migrations a resource with `[storage]` runs; None on a server without storage.
    pub fn storage_backend(&self) -> Option<&'static str> {
        self.storage.as_ref().map(|s| s.backend())
    }

    /// Where the running resource `id` was started from; None for one started from memory.
    pub fn resource_dir(&self, id: ResourceId) -> Option<PathBuf> {
        self.entry_of(id).and_then(|e| e.dir.clone())
    }

    /// Reads, checks and compiles the resource in `dir` without the host, so it may run off the loop: a resource with
    /// many models takes seconds here. Every file error fails here, before anything of the resource runs.
    pub fn prepare(dir: &Path, storage_backend: Option<&'static str>) -> Result<Prepared, ResourceError> {
        let manifest = manifest::load(dir)?;
        let mut scripts = Vec::new();
        let read = |file: &str| {
            let failed = |e: &dyn std::fmt::Display| ResourceError::Io(format!("{}: {e}", dir.join(file).display()));
            let path = files::file(dir, file).map_err(|e| failed(&e))?;
            std::fs::read_to_string(&path).map_err(|e| failed(&e))
        };
        for script in &manifest.server.scripts {
            scripts.push((script.clone(), read(script)?));
        }
        // Read and hashed before anything runs: the files announced are the files served.
        let models = compile_models(dir, &manifest.models)?;
        let client = if manifest.client.files.is_empty() && models.is_empty() {
            None
        } else {
            // The generation is given at the start: see `start_prepared`.
            Some(
                ClientResource::load(dir, &manifest.name, 0, &manifest.client.files, models)
                    .map_err(ResourceError::Manifest)?,
            )
        };
        let storage = match &manifest.storage {
            None => None,
            Some(section) => {
                let backend =
                    storage_backend.ok_or_else(|| ResourceError::Storage("this server runs without storage".into()))?;
                let files = section.migrations.of(backend).ok_or_else(|| {
                    ResourceError::Storage(format!(
                        "{}: no [storage.migrations] {backend} list for this server's storage",
                        manifest.name
                    ))
                })?;
                let mut migrations = Vec::new();
                for file in files {
                    migrations.push(Migration::new(file.clone(), read(file)?));
                }
                Some(migrations)
            }
        };
        Ok(Prepared {
            name: manifest.name,
            scripts,
            spec: StartSpec {
                dependencies: manifest.server.dependencies,
                exports: manifest.server.exports,
                dir: Some(dir.to_path_buf()),
                client,
                storage,
            },
        })
    }

    /// Starts a prepared resource; fail-closed as `start_resource_from_dir`.
    pub fn start_prepared(&mut self, prepared: Prepared) -> Result<ResourceId, ResourceError> {
        let Prepared {
            name,
            scripts,
            mut spec,
        } = prepared;
        // Taken here, not when the files were read: generations follow the order of the starts.
        if let Some(client) = &mut spec.client {
            client.generation = self.take_generation();
        }
        self.start_resource_with(&name, scripts, spec, |_| {})
    }

    /// In-memory start with client files — the test entry point for views.
    #[cfg(test)]
    pub(crate) fn start_resource_with_files(
        &mut self,
        name: &str,
        scripts: Vec<(String, String)>,
        files: Vec<(String, Vec<u8>)>,
        pre: impl FnOnce(&Lua),
    ) -> Result<ResourceId, ResourceError> {
        let generation = self.take_generation();
        let client = ClientResource::from_files(name, generation, files).map_err(ResourceError::Manifest)?;
        let spec = StartSpec {
            client: Some(client),
            ..StartSpec::default()
        };
        self.start_resource_with(name, scripts, spec, pre)
    }

    /// In-memory start of a resource with `[storage]` — the test entry point for `dlmp.db`.
    #[cfg(test)]
    pub(crate) fn start_resource_with_storage(
        &mut self,
        name: &str,
        scripts: Vec<(String, String)>,
        migrations: Vec<Migration>,
        pre: impl FnOnce(&Lua),
    ) -> Result<ResourceId, ResourceError> {
        let spec = StartSpec {
            storage: Some(migrations),
            ..StartSpec::default()
        };
        self.start_resource_with(name, scripts, spec, pre)
    }

    /// In-memory start with no dependencies/exports/dir — the test entry point.
    #[cfg(test)]
    pub(crate) fn start_resource(
        &mut self,
        name: &str,
        scripts: Vec<(String, String)>,
        pre: impl FnOnce(&Lua),
    ) -> Result<ResourceId, ResourceError> {
        self.start_resource_with(name, scripts, StartSpec::default(), pre)
    }

    /// Core start path. `pre` runs after bindings are installed but before any
    /// script executes — the seam tests use to inject observation probes.
    pub(super) fn start_resource_with(
        &mut self,
        name: &str,
        scripts: Vec<(String, String)>,
        spec: StartSpec,
        pre: impl FnOnce(&Lua),
    ) -> Result<ResourceId, ResourceError> {
        if self.resources.iter().any(|r| r.name == name) {
            return Err(ResourceError::DuplicateName(name.to_string()));
        }
        // Required dependencies must already be running (fail-closed). Batch boot
        // orders them first via `plan_startup`; an on-demand start relies on this.
        for dep in &spec.dependencies {
            if !self.resources.iter().any(|r| r.name == *dep && r.running) {
                return Err(ResourceError::MissingDependency {
                    resource: name.to_string(),
                    dependency: dep.clone(),
                });
            }
        }
        if spec.client.is_some() && !dispatch::is_installed(&self.dispatch) {
            // Announcing the files goes through the facade.
            return Err(ResourceError::NoDispatchContext);
        }
        // Opened, migrated and caught up with the previous run before any script runs. The VM owns the namespace: it closes
        // when the VM goes, after the requests already queued.
        let namespace = match spec.storage {
            None => None,
            Some(migrations) => {
                let storage = self
                    .storage
                    .as_mut()
                    .ok_or_else(|| ResourceError::Storage("this server runs without storage".into()))?;
                let namespace = storage
                    .open(name, migrations)
                    .map_err(|e| ResourceError::Storage(format!("{name}: {e}")))?;
                Some(Rc::new(namespace))
            }
        };
        let id = ResourceId(self.next_id);
        self.next_id += 1;

        // Base library is always loaded; everything else is opt-in. No os/io/package/debug; `coroutine` only for the
        // bindings, which take it out of the globals.
        let libs = StdLib::TABLE | StdLib::STRING | StdLib::MATH | StdLib::COROUTINE;
        let lua =
            Lua::new_with(libs, LuaOptions::default()).map_err(|e| ResourceError::Script(format!("vm init: {e}")))?;
        lua.set_memory_limit(dispatch::memory_limit())
            .map_err(|e| ResourceError::Script(format!("vm init: {e}")))?;
        let watchdog = Watchdog::new();
        bindings::install(
            &lua,
            bindings::InstallCtx {
                id,
                name,
                dir: spec.dir.clone(),
                dependencies: spec.dependencies.clone(),
                registries: self.registries.clone(),
                dispatch: self.dispatch.clone(),
                watchdog: watchdog.clone(),
                storage: namespace,
            },
        )
        .map_err(|e| ResourceError::Script(format!("bindings: {e}")))?;
        pre(&lua);

        // Top-level chunks run WITHOUT the facade even under `with_api`: actions are valid only in handler/timer dispatch, and
        // load time must not mutate the session.
        {
            let _no_api = dispatch::suspend(&self.dispatch);
            for (chunk, code) in &scripts {
                let guard = watchdog.arm();
                let result = lua.load(code.as_str()).set_name(format!("{name}/{chunk}")).exec();
                drop(guard);
                if let Err(e) = result {
                    self.registries.borrow_mut().purge_resource(id);
                    return Err(ResourceError::Script(format!("{name}/{chunk}: {e}")));
                }
            }
        }

        // Resolve declared exports to live globals; a non-function is a fail-closed start error.
        {
            let globals = lua.globals();
            for export in &spec.exports {
                match globals.get::<Value>(export.as_str()) {
                    Ok(Value::Function(func)) => self.registries.borrow_mut().exports.push(registry::ExportEntry {
                        resource: id,
                        resource_name: name.to_string(),
                        name: export.clone(),
                        lua: lua.clone(),
                        func,
                        watchdog: watchdog.clone(),
                    }),
                    _ => {
                        self.registries.borrow_mut().purge_resource(id);
                        return Err(ResourceError::MissingExport {
                            resource: name.to_string(),
                            export: export.clone(),
                        });
                    }
                }
            }
        }

        self.resources.push(ResourceEntry {
            id,
            name: name.to_string(),
            lua,
            running: false,
            watchdog,
            dependencies: spec.dependencies,
            dir: spec.dir,
        });

        // Announced before `resource_start`, so a view it opens reaches clients after its manifest. A failed start takes
        // it back with the other owned entities.
        if let Some(client) = spec.client {
            let client = Arc::new(client);
            self.client_store
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .insert(name.to_string(), client.clone());
            self.registries
                .borrow_mut()
                .client_resources
                .push((id, name.to_string()));
            let added = dispatch::access(&self.dispatch, |api, sends| {
                api.add_client_resource(client).map(|v| sends.extend(v))
            });
            if let Err(e) = added
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()))
            {
                self.client_store
                    .write()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(name);
                self.registries.borrow_mut().purge_resource(id);
                self.resources.retain(|r| r.id != id);
                return Err(ResourceError::Script(format!("client files: {e}")));
            }
        }

        // A broken resource_start fails the start; the rollback removes what it created through the facade, so nothing
        // outlives its owner.
        if let Err(e) = self.dispatch_event("resource_start", ElementId::ResourceRoot(id), true) {
            if let Err(count) = self.remove_owned_entities(id) {
                warn!("resource '{name}': {count} entity(ies) from the failed start were not removed (no facade)");
            }
            self.registries.borrow_mut().purge_resource(id);
            self.resources.retain(|r| r.id != id);
            return Err(e);
        }

        self.resources
            .iter_mut()
            .find(|r| r.id == id)
            .expect("just pushed")
            .running = true;
        info!("resource '{name}' started (id {})", id.0);
        Ok(id)
    }

    /// The mode text a resource set for the server query; empty when none did.
    pub fn mode_text(&self) -> String {
        self.registries
            .borrow()
            .mode_text
            .as_ref()
            .map(|(_, text)| text.clone())
            .unwrap_or_default()
    }

    /// Stop: `resource_stop` dispatch (errors logged), remove owned entities through the facade, revoke commands, handlers
    /// and timers, drop the VM. A resource owning entities can only be stopped under `with_api`; otherwise the stop is rejected
    /// up front rather than leaking them.
    pub fn stop_resource(&mut self, id: ResourceId) -> Result<(), ResourceError> {
        self.stop(id, false)
    }

    /// Server shutdown: stops every resource, each after the ones that depend on it, so its `resource_stop` can still
    /// call its dependencies and queue its last storage writes. Nobody is kicked by the auth resource's stop: the server
    /// is going away. Needs `with_api`.
    pub fn stop_all(&mut self) {
        while let Some(id) = self.next_to_stop() {
            if let Err(e) = self.stop(id, true) {
                warn!("shutdown: a resource did not stop: {e}");
                break;
            }
        }
    }

    // The latest started resource no other one depends on.
    fn next_to_stop(&self) -> Option<ResourceId> {
        self.resources
            .iter()
            .rev()
            .find(|r| {
                !self
                    .resources
                    .iter()
                    .any(|o| o.id != r.id && o.dependencies.contains(&r.name))
            })
            .map(|r| r.id)
    }

    fn stop(&mut self, id: ResourceId, shutdown: bool) -> Result<(), ResourceError> {
        let Some(idx) = self.resources.iter().position(|r| r.id == id) else {
            return Err(ResourceError::UnknownResource);
        };
        let ends_auth = !shutdown && self.auth_resource_id() == Some(id);
        if (ends_auth || self.registries.borrow().owns_entities(id)) && !dispatch::is_installed(&self.dispatch) {
            return Err(ResourceError::NoDispatchContext);
        }
        // Dependencies order startup but don't lock at runtime: stopping a dependency is allowed (warned); calls into it error
        // until it is started again.
        let stopping = self.resources[idx].name.clone();
        let dependents: Vec<String> = self
            .resources
            .iter()
            .filter(|r| r.id != id && r.running && r.dependencies.contains(&stopping))
            .map(|r| r.name.clone())
            .collect();
        if !dependents.is_empty() {
            warn!(
                "stopping resource '{stopping}' while dependents are running: {}",
                dependents.join(", ")
            );
        }
        if self.resources[idx].running {
            let _ = self.dispatch_event("resource_stop", ElementId::ResourceRoot(id), false);
        }
        // Fail-closed (ADR 0052): with the auth resource gone nothing vouches for anyone, waiting or playing.
        if ends_auth {
            warn!("auth resource '{stopping}' stopping: everyone is disconnected and nobody gets in until it runs");
            let _ = dispatch::access(&self.dispatch, |api, sends| {
                sends.extend(api.end_auth(AUTH_STOPPED_TEXT))
            });
        }

        // Entity cleanup after the stop dispatch, so entities created by resource_stop are covered too.
        if let Err(count) = self.remove_owned_entities(id) {
            warn!(
                "resource '{}' owned {count} entity(ies) but the dispatch context vanished mid-stop; not removed",
                self.resources[idx].name
            );
        }

        self.registries.borrow_mut().purge_resource(id);
        let entry = self.resources.remove(idx);
        info!("resource '{}' stopped (id {})", entry.name, id.0);
        Ok(())
    }

    /// Reload = the resource's folder read again, then a full stop and a fresh start; needs `with_api` when entities are
    /// owned. Dependencies must still run. A file error leaves the running resource as it is. Returns the new id.
    pub fn reload_resource(&mut self, id: ResourceId) -> Result<ResourceId, ResourceError> {
        if self.entry_of(id).is_none() {
            return Err(ResourceError::UnknownResource);
        }
        let dir = self.resource_dir(id).ok_or(ResourceError::NotReloadable)?;
        let prepared = Self::prepare(&dir, self.storage_backend())?;
        self.reload_prepared(id, prepared)
    }

    /// `reload_resource` with the folder already read (`prepare`).
    pub fn reload_prepared(&mut self, id: ResourceId, prepared: Prepared) -> Result<ResourceId, ResourceError> {
        if self.entry_of(id).is_none() {
            return Err(ResourceError::UnknownResource);
        }
        self.stop_resource(id)?;
        self.start_prepared(prepared)
    }

    /// Orders a startup batch topologically by `dependencies`; a dependency outside the batch or a cycle fails the boot.
    /// Ties keep input order.
    pub fn plan_startup(&self, root: &Path, names: &[&str]) -> Result<Vec<PathBuf>, ResourceError> {
        // name -> its required dependencies, in input order.
        let mut deps: Vec<(String, Vec<String>)> = Vec::with_capacity(names.len());
        for name in names {
            let manifest = manifest::load(&root.join(name))?;
            deps.push((manifest.name, manifest.server.dependencies));
        }
        for (name, ds) in &deps {
            for d in ds {
                if !deps.iter().any(|(n, _)| n == d) {
                    return Err(ResourceError::MissingDependency {
                        resource: name.clone(),
                        dependency: d.clone(),
                    });
                }
            }
        }
        // Kahn's algorithm, emitting ready nodes in input order for stable output.
        let mut ordered: Vec<String> = Vec::with_capacity(deps.len());
        while ordered.len() < deps.len() {
            let Some((name, _)) = deps
                .iter()
                .find(|(name, ds)| !ordered.contains(name) && ds.iter().all(|d| ordered.contains(d)))
            else {
                let remaining: Vec<String> = deps
                    .iter()
                    .map(|(n, _)| n.clone())
                    .filter(|n| !ordered.contains(n))
                    .collect();
                return Err(ResourceError::DependencyCycle(remaining));
            };
            ordered.push(name.clone());
        }
        Ok(ordered.into_iter().map(|n| root.join(n)).collect())
    }

    /// Resources installed under `root` (a subdir with a readable `resource.toml`),
    /// each tagged running or merely installed — the operator `resource list` view.
    pub fn list_installed(&self, root: &Path) -> Vec<ResourceListing> {
        let mut out: Vec<ResourceListing> = Vec::new();
        if let Ok(entries) = std::fs::read_dir(root) {
            for entry in entries.flatten() {
                let dir = entry.path();
                if manifest::load(&dir).is_ok()
                    && let Some(name) = dir.file_name().map(|n| n.to_string_lossy().into_owned())
                {
                    let running = self.resources.iter().any(|r| r.name == name);
                    out.push(ResourceListing { name, running });
                }
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    /// Id of a running resource by name (operator commands take a name).
    pub fn resource_id(&self, name: &str) -> Option<ResourceId> {
        self.resources.iter().find(|r| r.name == name).map(|r| r.id)
    }

    /// Names of the currently running resources (the console `status` summary).
    pub fn running_resource_names(&self) -> Vec<&str> {
        self.resources
            .iter()
            .filter(|r| r.running)
            .map(|r| r.name.as_str())
            .collect()
    }

    /// Removes what the resource owns through the facade; already-gone entities are skipped. `Err(count)` without a
    /// facade (records kept).
    fn remove_owned_entities(&self, id: ResourceId) -> Result<(), usize> {
        let entities = self.registries.borrow().owned.of(id);
        let theme = self.registries.borrow().ui_theme_owner == Some(id);
        let hud = self.registries.borrow().hud_writers.contains(&id);
        let effects = self.registries.borrow().effect_owners.contains(&id);
        let actions = self.registries.borrow().owned_actions_of(id);
        let platform_keys = self.registries.borrow().owned_platform_keys_of(id);
        let offers = self.registries.borrow().offers_of(id);
        let voice_distances = self.registries.borrow().voice_distance_writers.contains(&id);
        let dialogs = self.registries.borrow().dialogs_of(id);
        let passive_tables = self.registries.borrow().passive_tables_of(id);
        let menus = self.registries.borrow().menus_of(id);
        let edit_sessions = self.registries.borrow().edit_sessions_of(id);
        let views = self.registries.borrow().views_of(id);
        let client_resources: Vec<String> = self
            .registries
            .borrow()
            .client_resources
            .iter()
            .filter(|(r, _)| *r == id)
            .map(|(_, name)| name.clone())
            .collect();
        if entities.is_empty()
            && !theme
            && !hud
            && !effects
            && actions.is_empty()
            && platform_keys.is_empty()
            && offers.is_empty()
            && !voice_distances
            && dialogs.is_empty()
            && passive_tables.is_empty()
            && menus.is_empty()
            && edit_sessions.is_empty()
            && views.is_empty()
            && client_resources.is_empty()
        {
            return Ok(());
        }
        dispatch::access(&self.dispatch, |api, sends| {
            // Ahead of its objects: the client stops its tool before they leave.
            for &player in &edit_sessions {
                sends.extend(api.end_edit(player));
            }
            // In creation order; an object already gone with its parent is skipped like any entity already gone.
            for entity in &entities {
                if let Ok(v) = entity.remove(api) {
                    sends.extend(v);
                }
            }
            if theme && let Ok(v) = api.set_ui_theme(crate::protocol::UiTheme::default()) {
                sends.extend(v);
            }
            if hud {
                sends.extend(api.remove_hud_owner(crate::sdk::HudOwner(id.0)));
            }
            if effects {
                sends.extend(api.remove_effects_of(crate::sdk::EffectOwner(id.0)));
            }
            for name in &actions {
                if let Ok(v) = api.unregister_action(name) {
                    sends.extend(v);
                }
            }
            for &action in &platform_keys {
                if let Ok(v) = api.reset_platform_action_key(action) {
                    sends.extend(v);
                }
            }
            if voice_distances {
                api.reset_voice_distances(crate::voice::DistanceOwner(id.0));
            }
            for &(player, dialog) in &dialogs {
                sends.extend(api.hide_dialog_if_open(player, dialog));
            }
            for &(player, table) in &passive_tables {
                sends.extend(api.hide_passive_table_if_open(player, table));
            }
            for &(player, menu) in &menus {
                sends.extend(api.hide_menu_if_open(player, menu));
            }
            for &(player, offer) in &offers {
                sends.extend(api.hide_offer_if_open(player, offer));
            }
            for &(player, view) in &views {
                sends.extend(api.close_view(player, view));
            }
            // After its views: the HTTP endpoint stops serving the files with the manifest gone.
            for name in &client_resources {
                sends.extend(api.remove_client_resource(name));
                self.client_store
                    .write()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(name);
            }
        })
        .map_err(|_| {
            entities.len()
                + usize::from(theme)
                + usize::from(hud)
                + usize::from(effects)
                + actions.len()
                + platform_keys.len()
                + usize::from(voice_distances)
                + dialogs.len()
                + passive_tables.len()
                + menus.len()
                + offers.len()
                + edit_sessions.len()
                + views.len()
                + client_resources.len()
        })
    }

    /// Earliest pending timer deadline, if any — drives the main-loop sleep.
    pub fn next_timer_deadline(&self) -> Option<Instant> {
        self.registries
            .borrow()
            .timers
            .iter()
            .filter(|t| t.control.active.get() && !t.control.cancelled.get())
            .map(|t| t.control.next_due.get())
            .min()
    }

    /// Fires due timers, each at most once per tick; after a stall the next run is `now + interval` (no burst). Errors are
    /// logged and never cancel a repeating timer.
    pub fn tick_timers(&mut self, now: Instant) {
        let due: Vec<(ResourceId, mlua::Function, Vec<mlua::Value>, Rc<registry::TimerControl>)> = {
            let mut reg = self.registries.borrow_mut();
            reg.timers.retain(|t| !t.control.cancelled.get());
            let mut due = Vec::new();
            for t in reg.timers.iter_mut() {
                if t.control.next_due.get() > now {
                    continue;
                }
                due.push((t.resource, t.func.clone(), t.args.clone(), t.control.clone()));
                match &mut t.remaining {
                    Some(n) => {
                        *n -= 1;
                        if *n == 0 {
                            t.control.active.set(false);
                        } else {
                            t.control.next_due.set(now + t.interval);
                        }
                    }
                    None => t.control.next_due.set(now + t.interval),
                }
            }
            reg.timers.retain(|t| t.control.active.get());
            due
        };

        for (rid, func, args, control) in due {
            // A callback earlier in this tick may have cancelled a sibling that
            // was already snapshotted as due — honor the cancel, do not fire it.
            if control.cancelled.get() {
                continue;
            }
            let Some(entry) = self.entry_of(rid) else { continue };
            set_context(&entry.lua, None, None);
            let guard = entry.watchdog.arm();
            let result = func.call::<()>(MultiValue::from_vec(args));
            drop(guard);
            if let Err(e) = result {
                warn!(target: SCRIPT_ERRORS, "timer callback error: {e}");
            }
            if let Some(entry) = self.entry_of(rid) {
                clear_context(&entry.lua);
            }
        }

        // Cancelled timers are purged here (cancel only flags), or they'd linger until stop.
        self.registries
            .borrow_mut()
            .timers
            .retain(|t| t.control.active.get() && !t.control.cancelled.get());
    }

    /// Hands each answer to the task or the callback that waits for it; a stopped resource hears nothing, a failed write
    /// nobody waits for is logged, also after its resource stopped.
    pub fn deliver_storage(&mut self, completions: Vec<Completion>) {
        for done in completions {
            let call = {
                let mut reg = self.registries.borrow_mut();
                let at = reg.storage_calls.iter().position(|c| c.ticket == done.ticket);
                at.map(|i| reg.storage_calls.remove(i))
            };
            let Some(call) = call else { continue };
            let name = call.resource_name;
            self.answer(
                call.resource,
                done.ticket,
                call.callback,
                done.reply,
                bindings::storage_reply_args,
                |reply| unanswered(&name, &reply),
                "storage",
            );
        }
    }

    /// Gives the resources the server's HTTP client (`dlmp.http`); without it every request fails.
    pub fn set_http(&mut self, fetcher: crate::fetch::Fetcher) {
        self.registries.borrow_mut().http = Some(Arc::new(fetcher));
    }

    /// Hands each HTTP answer to the task or the callback that waits for it; a request a stop aborted is not answered,
    /// and a failure nobody waits for is logged.
    pub fn deliver_http(&mut self, done: Vec<crate::fetch::Done>) {
        for done in done {
            let call = {
                let mut reg = self.registries.borrow_mut();
                let at = reg.http_calls.iter().position(|c| c.ticket == done.ticket);
                at.map(|i| reg.http_calls.remove(i))
            };
            let Some(call) = call else { continue };
            let (name, host) = (call.resource_name, call.host);
            self.answer(
                call.resource,
                done.ticket,
                call.callback,
                done.result,
                bindings::http_reply_args,
                |result| {
                    if let Err(e) = result {
                        warn!("resource '{name}': HTTP request to {host} failed: {e}");
                    }
                },
                "HTTP",
            );
        }
    }

    // Resumes the task waiting for `ticket` with `answer`, or else calls `callback` with it; with neither, or when the
    // task's connection ended, `unanswered` gets it. A stopped resource hears nothing.
    #[allow(clippy::too_many_arguments)]
    fn answer<A>(
        &mut self,
        resource: ResourceId,
        ticket: u64,
        callback: Option<mlua::Function>,
        answer: A,
        args: fn(&Lua, A) -> mlua::Result<MultiValue>,
        unanswered: impl FnOnce(A),
        kind: &str,
    ) {
        if let Some(task) = tasks::take_waiting(&self.registries, ticket)
            && let Some(entry) = self.entry_of(task.resource)
        {
            let owner = tasks::Owner {
                resource: entry.id,
                name: entry.name.clone(),
                watchdog: entry.watchdog.clone(),
                registries: self.registries.clone(),
                dispatch: self.dispatch.clone(),
            };
            // Otherwise the task is dropped, and nobody waits for the answer any more.
            if tasks::may_resume(&owner, &task) {
                set_context(&entry.lua, None, None);
                let answer = args(&entry.lua, answer);
                tasks::resume(&entry.lua, &owner, task, answer);
                if let Some(entry) = self.entry_of(owner.resource) {
                    clear_context(&entry.lua);
                }
                return;
            }
        }
        let Some(callback) = callback else {
            unanswered(answer);
            return;
        };
        let Some(entry) = self.entry_of(resource) else { return };
        set_context(&entry.lua, None, None);
        let guard = entry.watchdog.arm();
        let result = args(&entry.lua, answer).and_then(|args| callback.call::<()>(args));
        drop(guard);
        if let Some(entry) = self.entry_of(resource) {
            if let Err(e) = result {
                warn!(target: SCRIPT_ERRORS, "resource '{}': {kind} callback error: {e}", entry.name);
            }
            clear_context(&entry.lua);
        }
    }

    /// Storage requests still waiting for their answer, with the writes a stopped resource left behind.
    pub(crate) fn storage_pending(&self) -> usize {
        self.registries.borrow().storage_calls.len()
    }

    /// HTTP requests still waiting for their answer.
    #[cfg(test)]
    pub(crate) fn http_pending(&self) -> usize {
        self.registries.borrow().http_calls.len()
    }

    /// Calls the export `func` of the running `resource` from `caller`, a Lua state outside the host, as one resource
    /// calls another. Run it inside `with_api`: the callee may act through the facade.
    pub(crate) fn call_export(
        &self,
        caller: &Lua,
        resource: &str,
        func: &str,
        args: MultiValue,
    ) -> mlua::Result<MultiValue> {
        bindings::call_export_from(caller, &self.registries, &self.dispatch, resource, func, args)
    }

    /// Password jobs still waiting for their answer.
    pub(crate) fn secrets_pending(&self) -> usize {
        self.registries.borrow().secret_calls.len()
    }

    /// Tasks waiting for an answer.
    #[cfg(test)]
    pub(crate) fn tasks_waiting(&self) -> usize {
        self.registries.borrow().tasks.len()
    }

    pub(super) fn entry_of(&self, id: ResourceId) -> Option<&ResourceEntry> {
        self.resources.iter().find(|r| r.id == id)
    }

    /// Test-only VM access (in-VM eval assertions); production code goes
    /// through `entry_of` to keep the watchdog paired with every Lua entry.
    #[cfg(test)]
    pub(super) fn vm_of(&self, id: ResourceId) -> Option<&Lua> {
        self.entry_of(id).map(|r| &r.lua)
    }

    pub fn event_handler_count(&self, id: ResourceId) -> usize {
        self.registries
            .borrow()
            .events
            .iter()
            .filter(|h| h.resource == id)
            .count()
    }

    pub fn command_handler_count(&self, id: ResourceId) -> usize {
        self.registries
            .borrow()
            .commands
            .iter()
            .filter(|c| c.resource == id)
            .count()
    }

    /// Pickups the resource still holds cleanup-owner records for.
    pub fn owned_pickup_count(&self, id: ResourceId) -> usize {
        self.registries.borrow().owned.ids_of::<PickupId>(id).len()
    }

    /// Vehicles the resource still holds cleanup-owner records for.
    pub fn owned_vehicle_count(&self, id: ResourceId) -> usize {
        self.registries.borrow().owned.ids_of::<VehicleId>(id).len()
    }

    /// Running resources, their active timers and the live memory of their Lua states (`perf`). Each state is collected in
    /// full first: garbage the incremental collector has not reached yet would hide whether memory leaks.
    pub fn census(&self) -> crate::perf::ResourceCensus {
        let running: Vec<&ResourceEntry> = self.resources.iter().filter(|r| r.running).collect();
        crate::perf::ResourceCensus {
            running: running.len(),
            timers: running.iter().map(|r| self.timer_count(r.id)).sum(),
            lua_bytes: running.iter().map(|r| live_lua_bytes(&r.lua)).sum(),
        }
    }

    /// Active (not yet exhausted/cancelled) timers owned by the resource.
    /// Cancelled entries awaiting their purge-on-tick are not counted.
    pub fn timer_count(&self, id: ResourceId) -> usize {
        self.registries
            .borrow()
            .timers
            .iter()
            .filter(|t| t.resource == id && t.control.active.get() && !t.control.cancelled.get())
            .count()
    }
}

#[cfg(test)]
thread_local! {
    static UNANSWERED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// The failures of storage requests nobody waited for, logged on this thread since the last call.
#[cfg(test)]
pub(crate) fn take_unanswered_failures() -> Vec<String> {
    UNANSWERED.take()
}

// Logs the failure of a request whose answer nobody waits for any more.
fn unanswered(resource_name: &str, reply: &Reply) {
    if let Reply::Failed(e) = reply {
        warn!("resource '{resource_name}': storage request failed: {e}");
        #[cfg(test)]
        UNANSWERED.with_borrow_mut(|failures| failures.push(e.clone()));
    }
}

fn live_lua_bytes(lua: &Lua) -> usize {
    // Twice: a userdata's finalizer runs in the first collection, and its memory is freed in the second.
    let _ = lua.gc_collect();
    let _ = lua.gc_collect();
    lua.used_memory()
}

/// Reads and compiles the resource's models (ADR 0074): a model whose base is not a plain object model the game keeps
/// whole, or whose files break a limit, refuses the start.
fn compile_models(
    dir: &Path,
    models: &std::collections::BTreeMap<String, super::manifest::ModelSection>,
) -> Result<Vec<(String, u16, crate::resource_models::CompiledModel)>, ResourceError> {
    use crate::object_models::{is_object_model, model_breakable, model_scalable};
    use crate::resource_models::{MAX_COLLISION_FILE, MAX_MESH_FILE, compile};
    let read = |name: &str, file: &str, limit: usize| -> Result<Vec<u8>, ResourceError> {
        let failed = |e: &dyn std::fmt::Display| ResourceError::Manifest(format!("model '{name}': '{file}': {e}"));
        let path = files::file(dir, file).map_err(|e| failed(&e))?;
        // Before the read: a file over the limit is not held in memory first.
        if std::fs::metadata(&path).map_err(|e| failed(&e))?.len() > limit as u64 {
            return Err(failed(&format!("over {limit} bytes")));
        }
        std::fs::read(&path).map_err(|e| failed(&e))
    };
    let mut out = Vec::with_capacity(models.len());
    for (name, model) in models {
        // Clients copy a plain object model only: one without a damaged look or a time of day, which is what keeps a
        // model at its own size.
        if !is_object_model(model.base) || model_breakable(model.base) || !model_scalable(model.base) {
            return Err(ResourceError::Manifest(format!(
                "model '{name}': base {} must be a plain object model the game does not break, without a damaged look \
                 or a time of day",
                model.base
            )));
        }
        let mesh = read(name, &model.mesh, MAX_MESH_FILE)?;
        let collision = match &model.collision {
            Some(file) => Some(read(name, file, MAX_COLLISION_FILE)?),
            None => None,
        };
        let compiled = compile(&mesh, collision.as_deref())
            .map_err(|e| ResourceError::Manifest(format!("model '{name}': {e}")))?;
        out.push((name.clone(), model.base, compiled));
    }
    Ok(out)
}
