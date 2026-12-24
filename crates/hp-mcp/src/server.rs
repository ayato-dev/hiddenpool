//! What the protocol asks of a server.

use hp_domain::command::CommandName;
use rmcp::handler::server::ServerHandler;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, Implementation, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer};
use serde_json::Value;

use crate::{Guest, Host, answer, tools};

#[derive(Debug, Clone)]
pub struct Server<H> {
    pub host: H,
    pub version: String,
    /// Whoever has come through the channel. By the address every request brings its key.
    pub guest: Option<Guest>,
}

impl<H: Host> Server<H> {
    fn guest(&self, context: &RequestContext<RoleServer>) -> Result<Guest, ErrorData> {
        let parts = context.extensions.get::<http::request::Parts>();
        let brought = parts
            .and_then(|parts| parts.extensions.get::<Guest>())
            .copied();
        let guest = self.guest.or(brought);
        guest.ok_or_else(|| ErrorData::invalid_request("no key", None))
    }
}

fn shown_out() -> ErrorData {
    ErrorData::invalid_request("HiddenPool does not know this key any more", None)
}

impl<H: Host> ServerHandler for Server<H> {
    fn get_info(&self) -> ServerConfig {
        let tools = ServerCapabilities::builder().enable_tools().build();
        ServerConfig::new(tools)
            .with_server_info(Implementation::new("hiddenpool", self.version.clone()))
            .with_instructions(answer::INSTRUCTIONS)
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let guest = self.guest(&context)?;
        let rights = self.host.rights(guest).await.ok_or_else(shown_out)?;
        Ok(ListToolsResult::with_all_items(tools::list(&rights)))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let guest = self.guest(&context)?;
        let name = CommandName::parse(&request.name).filter(|name| name.area().is_some());
        let name = name.ok_or_else(|| {
            ErrorData::invalid_params(format!("there is no tool {}", request.name), None)
        })?;
        let params = Value::Object(request.arguments.unwrap_or_default());
        let told = tokio::select! {
            told = self.host.call(guest, name, params) => told,
            () = context.ct.cancelled() => {
                return Err(ErrorData::internal_error("the call was cancelled", None));
            }
        };
        let result = match told {
            Ok(value) => answer::done(name, &value),
            Err(refusal) => answer::refused(name, &refusal),
        };
        Ok(result.into())
    }
}
