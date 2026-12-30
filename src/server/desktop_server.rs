use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use anyhow::Result;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler, tool, tool_handler, tool_router};
use tokio::task::{self, JoinError};

use super::constants::{
    ACT_DESCRIPTION, INSTRUCTIONS, LOOK_DESCRIPTION, SHOW_TEXT_DESCRIPTION, WATCH_DESCRIPTION,
};
use super::dispatcher::Dispatcher;
use crate::act::ActRequest;
use crate::call::Call;
use crate::look::LookRequest;
use crate::prompter::{ShowTextRequest, TextPresenter};
use crate::report::{Report, ReportPart};
use crate::watch::WatchRequest;

#[derive(Clone)]
pub struct DesktopServer {
    dispatcher: Arc<Mutex<Dispatcher>>,
    tool_router: ToolRouter<Self>,
}

#[tool_router]
impl DesktopServer {
    pub fn new() -> Result<Self> {
        Ok(Self {
            dispatcher: Arc::new(Mutex::new(Dispatcher::new()?)),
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

    #[tool(description = WATCH_DESCRIPTION, annotations(title = "Watch the desktop", read_only_hint = true))]
    async fn watch(
        &self,
        Parameters(request): Parameters<WatchRequest>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        Ok(self.handle(Call::Watch(request), context).await)
    }

    #[tool(description = SHOW_TEXT_DESCRIPTION, annotations(title = "Show text on the screen", read_only_hint = false))]
    async fn show_text(
        &self,
        Parameters(request): Parameters<ShowTextRequest>,
    ) -> Result<CallToolResult, ErrorData> {
        let outcome = task::spawn_blocking(move || TextPresenter::present(&request)).await;
        Ok(self.answer(outcome))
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
