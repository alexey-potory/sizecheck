use std::path::PathBuf;

use anyhow::{Context, Result};
use rmcp::{
    ErrorData, RoleServer, ServerHandler, ServiceExt,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ErrorCode, Implementation,
        ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
    },
    service::RequestContext,
    transport::stdio,
};
use serde_json::json;

use super::{Caller, human, invoke};
use input::ToolName;

mod input;
mod schema;

pub(super) async fn serve(root: PathBuf) -> Result<()> {
    let server = Server { root }
        .serve(stdio())
        .await
        .context("Cannot start the sizecheck MCP server")?;
    server
        .waiting()
        .await
        .context("MCP server stopped unexpectedly")?;
    Ok(())
}

struct Server {
    root: PathBuf,
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("sizecheck", env!("CARGO_PKG_VERSION")))
            .with_instructions("Check file sizes after your final code changes. Review findings before approving them.")
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let root = self.root.clone();
        let human_mode = tokio::task::spawn_blocking(move || human(&root))
            .await
            .map_err(|error| {
                ErrorData::internal_error(format!("Cannot load approval policy: {error}"), None)
            })?
            // Keep doctor available when the configuration cannot be parsed.
            .unwrap_or(true);
        Ok(ListToolsResult {
            tools: schema::tools(human_mode),
            ..Default::default()
        })
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        ToolName::parse(name).map(schema::tool)
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let Some(tool) = ToolName::parse(&request.name) else {
            return Err(ErrorData::new(
                ErrorCode::METHOD_NOT_FOUND,
                format!("Unknown sizecheck tool '{}'.", request.name),
                None,
            ));
        };
        let request = match tool.request(request.arguments.unwrap_or_default()) {
            Ok(request) => request,
            Err(error) => {
                return Ok(CallToolResult::structured_error(json!({
                    "status": "error",
                    "code": "invalid_arguments",
                    "message": format!("Invalid arguments for '{}'. {error}", tool.as_str()),
                }))
                .into());
            }
        };
        let root = self.root.clone();
        let response = tokio::task::spawn_blocking(move || invoke(&root, &request, Caller::Mcp))
            .await
            .map_err(|error| {
                ErrorData::internal_error(format!("Cannot complete tool call: {error}"), None)
            })?;
        let result = match response {
            Ok(value)
                if !matches!(
                    value["status"].as_str(),
                    Some("error" | "stale_review" | "incomplete" | "confirmation_required")
                ) =>
            {
                CallToolResult::structured(value)
            }
            Ok(value) => CallToolResult::structured_error(value),
            Err(error) => CallToolResult::structured_error(json!({
                "status": "error",
                "message": format!("{error:#}")
            })),
        };
        Ok(result.into())
    }
}
