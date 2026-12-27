use std::path::PathBuf;

use anyhow::{Context, Result, bail, ensure};
use rmcp::{
    ErrorData, RoleServer, ServerHandler, ServiceExt,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ErrorCode, Implementation,
        ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
    },
    service::RequestContext,
    transport::stdio,
};
use serde_json::{Value, json};

use super::{human, invoke};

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
        schema::tools(false)
            .into_iter()
            .find(|tool| tool.name == name)
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let root = self.root.clone();
        let tool = request.name.into_owned();
        if self.get_tool(&tool).is_none() {
            return Err(ErrorData::new(
                ErrorCode::METHOD_NOT_FOUND,
                format!("Unknown sizecheck tool '{tool}'."),
                None,
            ));
        }
        let mut args = Value::Object(request.arguments.unwrap_or_default());
        if tool == "check" {
            if let Err(error) = validate_check(&args) {
                return Ok(CallToolResult::structured_error(json!({
                    "status": "error",
                    "code": "invalid_arguments",
                    "message": error.to_string()
                }))
                .into());
            }
            if args["scope"] == "staged" {
                args["read_only"] = json!(true);
            }
        }
        let response = tokio::task::spawn_blocking(move || {
            if matches!(tool.as_str(), "approve" | "revoke") && human(&root)? {
                return Ok(json!({
                    "status": "error",
                    "code": "human_approval_required",
                    "message": "Project policy requires approvals and revocations through the CLI."
                }));
            }
            invoke(&root, &tool, args, true)
        })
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

fn validate_check(args: &Value) -> Result<()> {
    let fields = args
        .as_object()
        .context("Check arguments must be an object.")?;
    for (name, value) in fields {
        let expected = match name.as_str() {
            "scope"
                if matches!(
                    value.as_str(),
                    Some("project" | "changed" | "staged" | "paths")
                ) =>
            {
                continue;
            }
            "scope" => "project, changed, staged or paths",
            "paths"
                if value.as_array().is_some_and(|paths| {
                    paths
                        .iter()
                        .all(|path| path.as_str().is_some_and(|path| !path.trim().is_empty()))
                }) =>
            {
                continue;
            }
            "paths" => "an array of nonempty file or directory paths",
            "no_cache" | "read_only" | "summary_only" if value.is_boolean() => continue,
            "no_cache" | "read_only" | "summary_only" => "a boolean",
            "limit" | "offset" if value.as_u64().is_some_and(|n| usize::try_from(n).is_ok()) => {
                continue;
            }
            "limit" | "offset" => "a nonnegative integer",
            _ => bail!("Unknown check argument '{name}'."),
        };
        bail!("Check argument '{name}' must be {expected}.");
    }

    let has_paths = args["paths"]
        .as_array()
        .is_some_and(|paths| !paths.is_empty());
    ensure!(
        has_paths || args["scope"] != "paths",
        "Provide paths for the paths scope."
    );
    ensure!(
        !has_paths || args["scope"] == "paths",
        "Use the paths scope to select specific files."
    );
    Ok(())
}
