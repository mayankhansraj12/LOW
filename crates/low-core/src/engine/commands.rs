//! The engine's running of a permitted call ([`Engine::execute`]), the command turn of a
//! sub-agent's `bash`, the user's own `!command`, and what the engine does for background
//! commands ([`crate::procs`]): the user's "Keep running in the background", and the
//! reminders that tell the model one ended.

use super::*;

impl Engine {
    /// Run a permitted call, forwarding its live output as [`Event::ToolOutput`]. An
    /// interrupt or a shutdown cancels it, and `cancel` with it; other ops wait (see
    /// [`Self::defer`]).
    pub(super) async fn execute(
        &mut self,
        tool: &Arc<dyn Tool>,
        call: &ToolCall,
        cx: ToolCx,
        cancel: &CancellationToken,
    ) -> Result<tools::ToolOutput, ToolError> {
        let (live_tx, mut live_rx) = mpsc::unbounded_channel::<String>();
        let cx = ToolCx {
            live: Some(live_tx),
            ..cx
        };
        // Among a session's sub-agents, one command that may write runs at a time (2.9).
        let _turn = match self.command_turn(tool, call, &cx.cancel).await {
            Ok(turn) => turn,
            Err(e) => {
                if cx.cancel.is_cancelled() {
                    cancel.cancel();
                }
                return Err(e);
            }
        };
        // A command it starts in the background belongs to this point of the transcript
        // (a rewind before it stops it); `[shell]`'s limits apply as they are now.
        self.procs.at_item(self.ctx.next_item_id());
        let limits = crate::procs::Limits::of(&self.cfg.config.shell);
        let fut = crate::procs::with_limits(limits, tool.run(call.input.clone(), &cx));
        tokio::pin!(fut);
        let result = loop {
            tokio::select! {
                r = &mut fut => break r,
                Some(chunk) = live_rx.recv() => {
                    self.emit(Event::ToolOutput { call: call.id.clone(), chunk });
                }
                op = self.ops.recv() => match op {
                    Some(Op::Interrupt) => cx.cancel.cancel(),
                    Some(Op::Shutdown) | None => { cx.cancel.cancel(); cancel.cancel(); self.shutdown = true; }
                    Some(other) => self.defer(other),
                },
                Some(tx) = self.attach_rx.recv() => self.handle_attach(tx),
                ev = next_local(&mut self.extras.local_events) => self.local_event(ev),
                ask = next_ask(&mut self.proxy_asks) => self.domain_ask(ask),
            }
        };
        // Output written just before the tool returned.
        while let Ok(chunk) = live_rx.try_recv() {
            self.emit(Event::ToolOutput {
                call: call.id.clone(),
                chunk,
            });
        }
        // The command ended: no one waits for the answer to its domains' cards.
        self.domain_cards_done(true);
        if cx.cancel.is_cancelled() {
            cancel.cancel();
        }
        // The step's boundary: what ended meanwhile rides with its results.
        self.process_notes();
        result
    }

    /// Tell the model, with its next request, which background commands ended (and, in a
    /// new context epoch, which still run). Called at each step boundary and before the
    /// user's message goes in.
    pub(super) fn process_notes(&mut self) {
        for note in self.procs.notes(self.ctx.epoch().id) {
            self.ctx.queue_reminder(note);
        }
    }

    /// `Op::BackgroundCall`: the running `bash` call `call` goes on in the background. A
    /// full table refuses with a notice; a call that does not run is ignored.
    pub(super) fn background_call(&mut self, call: &str) {
        if let Err(e) = self.procs.background_call(call) {
            self.notice(Level::Warn, e);
        }
    }

    /// The command turn a sub-agent's `bash` call takes when the command may write (the
    /// classifier does not call it read-only): held while it runs. Waiting for it is told
    /// ([`low_types::Hold::Command`]); an interrupt ends the wait. `None` for anything else.
    pub(super) async fn command_turn(
        &mut self,
        tool: &Arc<dyn Tool>,
        call: &ToolCall,
        cancel: &CancellationToken,
    ) -> Result<Option<tokio::sync::OwnedMutexGuard<()>>, ToolError> {
        let Some(turn) = self.extras.child.as_ref().map(|c| c.bash_turn.clone()) else {
            return Ok(None);
        };
        if tool.name() != "bash" {
            return Ok(None);
        }
        let command = call
            .input
            .get("command")
            .and_then(Value::as_str)
            .unwrap_or("");
        if crate::permissions::classify(command, &self.cfg.cwd).read_only {
            return Ok(None);
        }
        if let Ok(guard) = turn.clone().try_lock_owned() {
            return Ok(Some(guard));
        }
        self.emit(Event::Held(low_types::Hold::Command {
            call: call.id.clone(),
        }));
        let lock = turn.lock_owned();
        tokio::pin!(lock);
        loop {
            tokio::select! {
                guard = &mut lock => return Ok(Some(guard)),
                _ = cancel.cancelled() => return Err(ToolError::Cancelled),
                op = self.ops.recv() => match op {
                    Some(Op::Interrupt) => cancel.cancel(),
                    Some(Op::Shutdown) | None => {
                        cancel.cancel();
                        self.shutdown = true;
                    }
                    Some(other) => self.defer(other),
                },
                Some(tx) = self.attach_rx.recv() => self.handle_attach(tx),
            }
        }
    }

    /// [`Command::RunShell`]: the user's `!command`, run as a `bash` call of their own.
    pub(super) async fn run_shell(&mut self, command: String, add_to_context: bool) {
        let command = command.trim().to_string();
        if command.is_empty() {
            self.notice(Level::Warn, "type a command after `!`");
            return;
        }
        self.shell_runs += 1;
        self.log(crate::session::Record::Shell {
            command: command.clone(),
        });
        let tool: Arc<dyn Tool> = Arc::new(tools::Bash);
        let call = ToolCall {
            id: format!("user-shell-{}", self.shell_runs),
            name: tool.name().to_string(),
            // The user's own commands get the longest a command may ask for.
            input: json!({
                "command": command,
                "timeout_ms": self.cfg.config.shell.max_timeout() * 1000,
            }),
        };
        let title = tool.title(&call.input);
        self.emit(Event::ToolStarted {
            call: call.id.clone(),
            name: call.name.clone(),
            title: title.clone(),
            label: None,
        });
        let started = Instant::now();
        let cancel = CancellationToken::new();
        // The user's own changes are not blamed on a command: no checkpoint around it.
        let cx = ToolCx {
            checkpoint: None,
            ..self.tool_cx(&call.id, cancel.child_token())
        };
        let not_run = |detail: &str| (false, Some(detail.to_string()), 0, None);
        let (ok, detail, tokens, spilled) = match self
            .permit(tool.as_ref(), &call, &title, &cx, &cancel)
            .await
        {
            Permit::Allow { .. } => match match self.refused_command(tool.as_ref()) {
                Some(reason) => Err(ToolError::Failed(reason)),
                None => self.execute(&tool, &call, cx, &cancel).await,
            } {
                Ok(out) => {
                    let (tokens, spilled) = if add_to_context {
                        self.share_output(&call.id, &command, &out)
                    } else {
                        (0, None)
                    };
                    (!out.is_error, out.detail, tokens, spilled)
                }
                Err(ToolError::Cancelled) => not_run("interrupted"),
                Err(e) => {
                    self.notice(Level::Error, format!("`{command}` failed: {e}"));
                    not_run("error")
                }
            },
            Permit::Refused(reason) => {
                self.notice(Level::Warn, format!("`{command}` was not run: {reason}"));
                not_run("denied")
            }
            Permit::NoUser { .. } => {
                let why = "it needs an approval, and no one is here to give it";
                self.notice(Level::Warn, format!("`{command}` was not run: {why}"));
                not_run("needs permission")
            }
            Permit::Denied(_) => not_run("denied"),
            Permit::Interrupted => not_run("interrupted"),
        };
        self.emit(Event::ToolFinished {
            call: call.id,
            summary: ToolSummary {
                ok,
                title,
                detail,
                tokens,
                elapsed_ms: started.elapsed().as_millis() as u64,
                spilled,
                allowed_by_mode: false,
                by_user: true,
            },
        });
    }

    /// Show the model a command the user ran, with its output capped like a tool result's,
    /// on the next message (append-only: nothing already sent changes). Returns the tokens
    /// that adds and where the full output was saved when it was cut.
    pub(super) fn share_output(
        &mut self,
        call_id: &str,
        command: &str,
        out: &tools::ToolOutput,
    ) -> (u32, Option<String>) {
        let admitted = self.ctx.admit("bash", call_id, out);
        let text = match &admitted.block {
            ContentBlock::ToolResult { content, .. } => low_types::result_text(content),
            _ => String::new(),
        };
        self.ctx.queue_reminder(format!(
            "The user ran a shell command in the project folder:\n$ {command}\n{text}"
        ));
        let spilled = admitted.spilled.map(|p| p.display().to_string());
        (admitted.tokens, spilled)
    }
}
