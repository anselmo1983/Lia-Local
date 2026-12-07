use anyhow::{Context, Result};
use clap::Parser;
use is_terminal::IsTerminal;
use std::io::{stdin, Read};

#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None)]
pub struct Cli {
    /// Select a LLM model
    #[clap(short, long)]
    pub model: Option<String>,
    /// Use the system prompt
    #[clap(long)]
    pub prompt: Option<String>,
    /// Select a role
    #[clap(short, long)]
    pub role: Option<String>,
    /// Start or join a session
    #[clap(short = 's', long)]
    pub session: Option<Option<String>>,
    /// Ensure the session is empty
    #[clap(long)]
    pub empty_session: bool,
    /// Ensure the new conversation is saved to the session
    #[clap(long)]
    pub save_session: bool,
    /// Start a agent
    #[clap(short = 'a', long)]
    pub agent: Option<String>,
    /// Set agent variables
    #[clap(long, value_names = ["NAME", "VALUE"], num_args = 2)]
    pub agent_variable: Vec<String>,
    /// Start a RAG
    #[clap(long)]
    pub rag: Option<String>,
    /// Select cognitive mode (local, local-rag, memory, research, systemone, hybrid)
    #[clap(long, value_name = "MODE")]
    pub mode: Option<String>,
    /// Keep current session strictly local (do not ingest summary into CT112)
    #[clap(long)]
    pub local_only: bool,
    /// Federation profile identity for scoped cognitive memory
    #[clap(long, value_name = "PROFILE")]
    pub profile: Option<String>,
    /// Show GPU & RAM resource controller status (JSON)
    #[clap(long)]
    pub resources_status: bool,
    /// Release GPU & RAM held by managed inference runtimes
    #[clap(long)]
    pub resources_release: bool,
    /// Reserve GPU for LIA Studio (Studio Mode) and release managed inference runtimes
    #[clap(long)]
    pub resources_reserve: bool,
    /// Clear Studio Mode reservation and resume local AI admission
    #[clap(long)]
    pub resources_resume: bool,
    /// Dynamically discover federated LIA OS capabilities & skills from CT112
    #[clap(long)]
    pub list_capabilities: bool,
    /// Execute an authorized federated skill via CT112
    #[clap(long, value_name = "SKILL")]
    pub run_skill: Option<String>,
    /// Discover MCP Hub tools dynamically (CT220 MCP Hub / CT112 fallback)
    #[clap(long)]
    pub mcp_tools: bool,
    /// Execute a governed MCP tool call (CT220 MCP Hub / CT112 fallback)
    #[clap(long, value_name = "TOOL")]
    pub mcp_call: Option<String>,
    /// Explicit approval flag for sensitive/mutating skills or MCP tools
    #[clap(long)]
    pub approved_sensitive: bool,
    /// Submit an async canonical job to CT201 Hermes (/v1/runs)
    #[clap(long, value_name = "PROMPT")]
    pub hermes_submit: Option<String>,
    /// Query status/progress of a CT201 Hermes canonical job (/v1/runs/{id})
    #[clap(long, value_name = "RUN_ID")]
    pub hermes_status: Option<String>,
    /// Cancel a running CT201 Hermes canonical job (/v1/runs/{id}/stop)
    #[clap(long, value_name = "RUN_ID")]
    pub hermes_cancel: Option<String>,
    /// Run Retrieval-First federated knowledge query (CT112 -> CT113, fallback CT114)
    #[clap(long, value_name = "QUERY")]
    pub knowledge_query: Option<String>,
    /// Revalidate a knowledge item against CT112/CT113/CT114
    #[clap(long, value_name = "QUERY")]
    pub knowledge_revalidate: Option<String>,
    /// Inspect CT112 SystemOne curation review queue
    #[clap(long)]
    pub knowledge_curation: bool,
    /// Generate governed knowledge cleanup plan in dry-run mode
    #[clap(long)]
    pub knowledge_cleanup_dry_run: bool,
    /// Rebuild the RAG to sync document changes
    #[clap(long)]
    pub rebuild_rag: bool,
    /// Execute a macro
    #[clap(long = "macro", value_name = "MACRO")]
    pub macro_name: Option<String>,
    /// Serve the LLM API and WebAPP
    #[clap(long, value_name = "ADDRESS")]
    pub serve: Option<Option<String>>,
    /// Execute commands in natural language
    #[clap(short = 'e', long)]
    pub execute: bool,
    /// Output code only
    #[clap(short = 'c', long)]
    pub code: bool,
    /// Include files, directories, or URLs
    #[clap(short = 'f', long, value_name = "FILE")]
    pub file: Vec<String>,
    /// Turn off stream mode
    #[clap(short = 'S', long)]
    pub no_stream: bool,
    /// Display the message without sending it
    #[clap(long)]
    pub dry_run: bool,
    /// Display information
    #[clap(long)]
    pub info: bool,
    /// Sync models updates
    #[clap(long)]
    pub sync_models: bool,
    /// List all available chat models
    #[clap(long)]
    pub list_models: bool,
    /// List all roles
    #[clap(long)]
    pub list_roles: bool,
    /// List all sessions
    #[clap(long)]
    pub list_sessions: bool,
    /// List all agents
    #[clap(long)]
    pub list_agents: bool,
    /// List all RAGs
    #[clap(long)]
    pub list_rags: bool,
    /// List all macros
    #[clap(long)]
    pub list_macros: bool,
    /// Show F10.3 performance governance status and budgets (zero model wakeup)
    #[clap(long)]
    pub perf_status: bool,
    /// Input text
    #[clap(trailing_var_arg = true)]
    text: Vec<String>,
}

impl Cli {
    pub fn text(&self) -> Result<Option<String>> {
        let mut stdin_text = String::new();
        if !stdin().is_terminal() {
            let _ = stdin()
                .read_to_string(&mut stdin_text)
                .context("Invalid stdin pipe")?;
        };
        match self.text.is_empty() {
            true => {
                if stdin_text.is_empty() {
                    Ok(None)
                } else {
                    Ok(Some(stdin_text))
                }
            }
            false => {
                if self.macro_name.is_some() {
                    let text = self
                        .text
                        .iter()
                        .map(|v| shell_words::quote(v))
                        .collect::<Vec<_>>()
                        .join(" ");
                    if stdin_text.is_empty() {
                        Ok(Some(text))
                    } else {
                        Ok(Some(format!("{text} -- {stdin_text}")))
                    }
                } else {
                    let text = self.text.join(" ");
                    if stdin_text.is_empty() {
                        Ok(Some(text))
                    } else {
                        Ok(Some(format!("{text}\n{stdin_text}")))
                    }
                }
            }
        }
    }
}
