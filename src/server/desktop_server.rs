use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use anyhow::Result;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{
    CallToolResult, ContentBlock, Implementation, JsonObject, MetaObject, ServerCapabilities,
    ServerConfig,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler, tool, tool_handler, tool_router};
use tokio::task::{self, JoinError};

use super::constants::{
    ACT_DESCRIPTION, INSTRUCTIONS, LOOK_DESCRIPTION, SHOW_TEXT_DESCRIPTION, WATCH_DESCRIPTION,
};
use super::dispatcher::Dispatcher;
use super::ring_waiter::RingWaiter;
use crate::act::ActRequest;
use crate::call::Call;
use crate::look::LookRequest;
use crate::prompter::{ShowTextRequest, TextPresenter};
use crate::report::{Report, ReportPart};
use crate::ring::{Bell, WaitEnd};
use crate::watch::{WatchMode, WatchRequest};

#[derive(Clone)]
pub struct DesktopServer {
    dispatcher: Arc<Mutex<Dispatcher>>,
    bell: Bell,
    tool_router: ToolRouter<Self>,
}

#[tool_router]
impl DesktopServer {
    const ALWAYS_LOAD: &'static str = "anthropic/alwaysLoad";

    pub fn new() -> Result<Self> {
        Ok(Self {
            dispatcher: Arc::new(Mutex::new(Dispatcher::new()?)),
            bell: Bell::new()?,
            tool_router: Self::tool_router(),
        })
    }

    pub fn release_held_input(&self) {
        Self::lock(&self.dispatcher).release_held_input();
    }

    #[tool(description = LOOK_DESCRIPTION, annotations(title = "Look at the desktop", read_only_hint = true))]
    async fn look(
        &self,
        Parameters(request): Parameters<LookRequest>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        Ok(self.handle(Call::Look(request), context).await)
    }

    #[tool(description = ACT_DESCRIPTION, annotations(title = "Act on the desktop", read_only_hint = false))]
    async fn act(
        &self,
        Parameters(request): Parameters<ActRequest>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let call = Call::Act {
            request,
            steps_done_before: 0,
        };
        Ok(self.handle(call, context).await)
    }

    #[tool(description = WATCH_DESCRIPTION, meta = Self::ready_without_tool_search(), annotations(title = "Watch the desktop", read_only_hint = true))]
    async fn watch(
        &self,
        Parameters(request): Parameters<WatchRequest>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        Ok(match request.mode {
            Some(WatchMode::Ring) => self.wait_for_ring(&request, context).await,
            Some(WatchMode::RingOff) => self.stop_listening_for_rings(),
            _ => self.handle(Call::Watch(request), context).await,
        })
    }

    #[tool(description = SHOW_TEXT_DESCRIPTION, meta = Self::ready_without_tool_search(), annotations(title = "Show text on the screen", read_only_hint = false))]
    async fn show_text(
        &self,
        Parameters(request): Parameters<ShowTextRequest>,
    ) -> Result<CallToolResult, ErrorData> {
        let outcome = task::spawn_blocking(move || TextPresenter::present(&request)).await;
        Ok(self.answer(outcome))
    }

    fn ready_without_tool_search() -> MetaObject {
        MetaObject(JsonObject::from_iter([(
            Self::ALWAYS_LOAD.to_owned(),
            true.into(),
        )]))
    }

    async fn wait_for_ring(
        &self,
        request: &WatchRequest,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        match RingWaiter::wait(&self.bell, request, &context).await {
            Ok(WaitEnd::Rang(ring)) => self.handle(Call::AnswerRing(ring), context).await,
            Ok(WaitEnd::OutOfTime) => CallToolResult::success(vec![ContentBlock::text(
                "the user has not rung yet; call watch with mode=ring again to go on waiting",
            )]),
            Ok(WaitEnd::EndedByLaterCall) => CallToolResult::success(vec![ContentBlock::text(
                "a later call to watch took over from this one, so there is nothing to do here",
            )]),
            Err(error) => CallToolResult::error(vec![ContentBlock::text(format!("{error:#}"))]),
        }
    }

    fn stop_listening_for_rings(&self) -> CallToolResult {
        CallToolResult::success(vec![ContentBlock::text(if self.bell.stop() {
            "the user can no longer ring for you"
        } else {
            "nobody was listening for a ring"
        })])
    }

    async fn handle(&self, call: Call, context: RequestContext<RoleServer>) -> CallToolResult {
        let dispatcher = Arc::clone(&self.dispatcher);
        let cancellation = context.ct;
        let outcome = task::spawn_blocking(move || {
            Self::lock(&dispatcher).handle(&call, move || cancellation.is_cancelled())
        })
        .await;
        self.answer(outcome)
    }

    fn answer(&self, outcome: Result<Result<Report>, JoinError>) -> CallToolResult {
        match outcome {
            Ok(Ok(report)) => CallToolResult::success(Self::content(report)),
            Ok(Err(error)) => CallToolResult::error(vec![ContentBlock::text(format!("{error:#}"))]),
            Err(crash) => {
                self.release_held_input();
                CallToolResult::error(vec![ContentBlock::text(format!(
                    "the server hit an internal error: {crash}"
                ))])
            }
        }
    }

    fn lock(dispatcher: &Mutex<Dispatcher>) -> MutexGuard<'_, Dispatcher> {
        dispatcher.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn content(report: Report) -> Vec<ContentBlock> {
        report
            .parts
            .into_iter()
            .fold(Vec::new(), |mut merged: Vec<ReportPart>, part| {
                match (merged.last_mut(), part) {
                    (Some(ReportPart::Text(text)), ReportPart::Text(next)) => {
                        text.push('\n');
                        text.push_str(&next);
                    }
                    (_, part) => merged.push(part),
                }
                merged
            })
            .into_iter()
            .map(|part| match part {
                ReportPart::Text(text) => ContentBlock::text(text),
                ReportPart::Image(image) => {
                    ContentBlock::image(image.base64, image.format.mime_type())
                }
            })
            .collect()
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for DesktopServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(
                env!("CARGO_PKG_NAME"),
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions(INSTRUCTIONS)
    }
}
