mod cli;
mod client;
mod config;
mod federation;
mod function;
mod knowledge;
mod perf;
mod rag;
mod render;
mod repl;
mod resources;
mod serve;
#[macro_use]
mod utils;

#[macro_use]
extern crate log;

use crate::cli::Cli;
use crate::client::{
    call_chat_completions, call_chat_completions_streaming, list_models, ModelType,
};
use crate::config::{
    ensure_parent_exists, list_agents, load_env_file, macro_execute, Config, GlobalConfig, Input,
    WorkingMode, CODE_ROLE, EXPLAIN_SHELL_ROLE, SHELL_ROLE, TEMP_SESSION_NAME,
};
use crate::render::render_error;
use crate::repl::Repl;
use crate::utils::*;

use anyhow::{anyhow, bail, Result};
use clap::Parser;
use inquire::Text;
use parking_lot::RwLock;
use simplelog::{format_description, ConfigBuilder, LevelFilter, SimpleLogger, WriteLogger};
use std::{env, process, sync::Arc};

#[tokio::main]
async fn main() -> Result<()> {
    load_env_file()?;
    let cli = Cli::parse();
    let text = cli.text()?;
    let working_mode = if cli.serve.is_some() {
        WorkingMode::Serve
    } else if text.is_none() && cli.file.is_empty() {
        WorkingMode::Repl
    } else {
        WorkingMode::Cmd
    };
    let info_flag = cli.info
        || cli.sync_models
        || cli.list_models
        || cli.list_roles
        || cli.list_agents
        || cli.list_rags
        || cli.list_macros
        || cli.list_sessions
        || cli.resources_status
        || cli.resources_release
        || cli.resources_reserve
        || cli.resources_resume
        || cli.list_capabilities
        || cli.run_skill.is_some()
        || cli.mcp_tools
        || cli.mcp_call.is_some()
        || cli.hermes_submit.is_some()
        || cli.hermes_status.is_some()
        || cli.hermes_cancel.is_some()
        || cli.knowledge_query.is_some()
        || cli.knowledge_revalidate.is_some()
        || cli.knowledge_curation
        || cli.knowledge_cleanup_dry_run
        || cli.perf_status;
    setup_logger(working_mode.is_serve())?;
    let config = Arc::new(RwLock::new(Config::init(working_mode, info_flag).await?));
    if let Err(err) = run(config, cli, text).await {
        render_error(err);
        std::process::exit(1);
    }
    Ok(())
}

async fn run(config: GlobalConfig, cli: Cli, text: Option<String>) -> Result<()> {
    let abort_signal = create_abort_signal();

    if cli.sync_models {
        let url = config.read().sync_models_url();
        return Config::sync_models(&url, abort_signal.clone()).await;
    }

    if cli.list_models {
        for model in list_models(&config.read(), ModelType::Chat) {
            println!("{}", model.id());
        }
        return Ok(());
    }
    if cli.list_roles {
        let roles = Config::list_roles(true).join("\n");
        println!("{roles}");
        return Ok(());
    }
    if cli.list_agents {
        let agents = list_agents().join("\n");
        println!("{agents}");
        return Ok(());
    }
    if cli.list_rags {
        let rags = Config::list_rags().join("\n");
        println!("{rags}");
        return Ok(());
    }
    if cli.list_macros {
        let macros = Config::list_macros().join("\n");
        println!("{macros}");
        return Ok(());
    }

    if cli.dry_run {
        config.write().dry_run = true;
    }

    if let Some(agent) = &cli.agent {
        let session = cli.session.as_ref().map(|v| match v {
            Some(v) => v.as_str(),
            None => TEMP_SESSION_NAME,
        });
        if !cli.agent_variable.is_empty() {
            config.write().agent_variables = Some(
                cli.agent_variable
                    .chunks(2)
                    .map(|v| (v[0].to_string(), v[1].to_string()))
                    .collect(),
            );
        }

        let ret = Config::use_agent(&config, agent, session, abort_signal.clone()).await;
        config.write().agent_variables = None;
        ret?;
    } else {
        if let Some(prompt) = &cli.prompt {
            config.write().use_prompt(prompt)?;
        } else if let Some(name) = &cli.role {
            config.write().use_role(name)?;
        } else if cli.execute {
            config.write().use_role(SHELL_ROLE)?;
        } else if cli.code {
            config.write().use_role(CODE_ROLE)?;
        }
        if let Some(session) = &cli.session {
            config
                .write()
                .use_session(session.as_ref().map(|v| v.as_str()))?;
        }
        if let Some(rag) = &cli.rag {
            Config::use_rag(&config, Some(rag), abort_signal.clone()).await?;
        }
    }
    if let Some(mode) = &cli.mode {
        let parsed = mode.parse::<crate::federation::CognitiveMode>()?;
        config.write().set_cognitive_mode(parsed);
    }
    if cli.local_only {
        config.write().set_session_local_only(true);
    }
    if let Some(profile) = &cli.profile {
        config.write().federation_profile = Some(profile.clone());
    }
    if cli.resources_status
        || cli.resources_release
        || cli.resources_reserve
        || cli.resources_resume
    {
        let action = if cli.resources_reserve {
            "reserve"
        } else if cli.resources_release {
            "release"
        } else if cli.resources_resume {
            "resume"
        } else {
            "status"
        };
        if let Some(daemon_snap) = try_daemon_resources_api(action).await {
            println!("{}", serde_json::to_string_pretty(&daemon_snap)?);
            return Ok(());
        }
        let ctrl = crate::resources::ResourceController::new(&Config::config_dir());
        let snap = if cli.resources_reserve {
            ctrl.reserve_studio("cli", "cli_studio_mode", None, 10_000)
                .await?
        } else if cli.resources_release {
            ctrl.release_resources(10_000).await?
        } else if cli.resources_resume {
            ctrl.resume_ai().await?
        } else {
            ctrl.status().await
        };
        println!("{}", serde_json::to_string_pretty(&snap)?);
        return Ok(());
    }
    if cli.list_capabilities {
        let (fed, identity) = {
            let cfg = config.read();
            (
                cfg.federation_client()?,
                crate::federation::FederationIdentity::from_config(
                    cfg.federation_profile.as_deref(),
                    cfg.federation_namespace.as_deref(),
                ),
            )
        };
        let catalog = fed.discover_capabilities(&identity).await;
        println!("{}", serde_json::to_string_pretty(&catalog)?);
        return Ok(());
    }
    if let Some(skill_id) = &cli.run_skill {
        let (fed, identity) = {
            let cfg = config.read();
            (
                cfg.federation_client()?,
                crate::federation::FederationIdentity::from_config(
                    cfg.federation_profile.as_deref(),
                    cfg.federation_namespace.as_deref(),
                ),
            )
        };
        let input_str = text.as_deref().unwrap_or("");
        let rec = fed
            .execute_skill(crate::federation::SkillRunRequest {
                skill_id,
                input: input_str,
                args: serde_json::json!({}),
                approved_sensitive: cli.approved_sensitive,
                local_only: cli.local_only,
                identity: &identity,
            })
            .await;
        println!("{}", serde_json::to_string_pretty(&rec)?);
        return Ok(());
    }
    if cli.mcp_tools {
        let (fed, identity) = {
            let cfg = config.read();
            (
                cfg.federation_client()?,
                crate::federation::FederationIdentity::from_config(
                    cfg.federation_profile.as_deref(),
                    cfg.federation_namespace.as_deref(),
                ),
            )
        };
        let mcp = crate::federation::McpHubClient::from_env(fed.base_url(), None);
        let catalog = mcp.discover_tools(&identity).await;
        println!("{}", serde_json::to_string_pretty(&catalog)?);
        return Ok(());
    }
    if let Some(tool_name) = &cli.mcp_call {
        let (fed, identity) = {
            let cfg = config.read();
            (
                cfg.federation_client()?,
                crate::federation::FederationIdentity::from_config(
                    cfg.federation_profile.as_deref(),
                    cfg.federation_namespace.as_deref(),
                ),
            )
        };
        let args = text
            .as_deref()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
            .unwrap_or_else(|| serde_json::json!({}));
        let mcp = crate::federation::McpHubClient::from_env(fed.base_url(), None);
        let rec = mcp
            .call_tool(crate::federation::McpCallRequest {
                tool_name,
                arguments: args,
                approved_sensitive: cli.approved_sensitive,
                local_only: cli.local_only,
                identity: &identity,
            })
            .await;
        println!("{}", serde_json::to_string_pretty(&rec)?);
        return Ok(());
    }
    if let Some(prompt) = &cli.hermes_submit {
        let (identity, profile) = {
            let cfg = config.read();
            (
                crate::federation::FederationIdentity::from_config(
                    cfg.federation_profile.as_deref(),
                    cfg.federation_namespace.as_deref(),
                ),
                cfg.federation_profile.clone(),
            )
        };
        let hermes = crate::federation::HermesRunsClient::from_env(None);
        let job = hermes
            .submit_job(
                &crate::federation::HermesJobSubmitRequest {
                    prompt: prompt.clone(),
                    model: None,
                    profile,
                    idempotency_key: None,
                    metadata: serde_json::json!({ "surface": "cli" }),
                },
                &identity,
                cli.local_only,
            )
            .await;
        println!("{}", serde_json::to_string_pretty(&job)?);
        return Ok(());
    }
    if let Some(run_id) = &cli.hermes_status {
        let (identity, profile) = {
            let cfg = config.read();
            (
                crate::federation::FederationIdentity::from_config(
                    cfg.federation_profile.as_deref(),
                    cfg.federation_namespace.as_deref(),
                ),
                cfg.federation_profile.clone(),
            )
        };
        let hermes = crate::federation::HermesRunsClient::from_env(None);
        let job = hermes
            .get_job_status(run_id, profile.as_deref(), &identity, cli.local_only)
            .await;
        println!("{}", serde_json::to_string_pretty(&job)?);
        return Ok(());
    }
    if let Some(run_id) = &cli.hermes_cancel {
        let (identity, profile) = {
            let cfg = config.read();
            (
                crate::federation::FederationIdentity::from_config(
                    cfg.federation_profile.as_deref(),
                    cfg.federation_namespace.as_deref(),
                ),
                cfg.federation_profile.clone(),
            )
        };
        let hermes = crate::federation::HermesRunsClient::from_env(None);
        let job = hermes
            .cancel_job(run_id, profile.as_deref(), &identity, cli.local_only)
            .await;
        println!("{}", serde_json::to_string_pretty(&job)?);
        return Ok(());
    }
    if let Some(q) = &cli.knowledge_revalidate {
        let (fed, identity) = {
            let cfg = config.read();
            (
                cfg.federation_client()?,
                crate::federation::FederationIdentity::from_config(
                    cfg.federation_profile.as_deref(),
                    cfg.federation_namespace.as_deref(),
                ),
            )
        };
        let kc = crate::knowledge::KnowledgeLifecycleClient::from_federation(&fed);
        let res = kc
            .revalidate_knowledge(
                &crate::knowledge::RevalidationRequest {
                    query: q.clone(),
                    expected_checksum: None,
                    allow_research: true,
                    local_only: cli.local_only,
                    scope: crate::federation::MemoryScope::Collective,
                },
                &identity,
            )
            .await;
        println!("{}", serde_json::to_string_pretty(&res)?);
        return Ok(());
    }
    if let Some(q) = &cli.knowledge_query {
        let (fed, identity) = {
            let cfg = config.read();
            (
                cfg.federation_client()?,
                crate::federation::FederationIdentity::from_config(
                    cfg.federation_profile.as_deref(),
                    cfg.federation_namespace.as_deref(),
                ),
            )
        };
        let kc = crate::knowledge::KnowledgeLifecycleClient::from_federation(&fed);
        let res = kc
            .retrieval_first_query(
                q,
                true,
                cli.local_only,
                &identity,
                crate::federation::MemoryScope::Collective,
            )
            .await;
        println!("{}", serde_json::to_string_pretty(&res)?);
        return Ok(());
    }
    if cli.knowledge_curation {
        let (fed, identity) = {
            let cfg = config.read();
            (
                cfg.federation_client()?,
                crate::federation::FederationIdentity::from_config(
                    cfg.federation_profile.as_deref(),
                    cfg.federation_namespace.as_deref(),
                ),
            )
        };
        let kc = crate::knowledge::KnowledgeLifecycleClient::from_federation(&fed);
        let queue = kc.fetch_curation_queue(&identity).await;
        println!("{}", serde_json::to_string_pretty(&queue)?);
        return Ok(());
    }
    if cli.knowledge_cleanup_dry_run {
        let fed_identity = {
            let cfg = config.read();
            cfg.federation_client().ok().map(|fed| {
                let identity = crate::federation::FederationIdentity::from_config(
                    cfg.federation_profile.as_deref(),
                    cfg.federation_namespace.as_deref(),
                );
                (fed, identity)
            })
        };
        let (candidates, used_fixture) = match fed_identity {
            Some((fed, identity)) => {
                let kc = crate::knowledge::KnowledgeLifecycleClient::from_federation(&fed);
                let queue = kc.fetch_curation_queue(&identity).await;
                crate::repl::cleanup_candidates_from_curation_queue(&queue)
            }
            None => crate::repl::cleanup_candidates_from_curation_queue(&serde_json::json!({})),
        };
        let plan = crate::knowledge::build_governed_cleanup_plan(&candidates);
        let mut out = serde_json::to_value(&plan)?;
        if let Some(obj) = out.as_object_mut() {
            obj.insert(
                "candidate_source".to_string(),
                serde_json::json!(if used_fixture {
                    "synthetic_dry_run_fixture"
                } else {
                    "ct112_curation_queue"
                }),
            );
        }
        println!("{}", serde_json::to_string_pretty(&out)?);
        return Ok(());
    }
    if cli.perf_status {
        let gov = crate::perf::PerformanceGovernor::new();
        let snap = gov.status_snapshot(crate::resources::ResourceState::Available);
        println!("{}", serde_json::to_string_pretty(&snap)?);
        return Ok(());
    }
    {
        let cfg = config.read();
        let spool_path = cfg.spool_file();
        let has_pending_spool = spool_path.metadata().map(|m| m.len() > 0).unwrap_or(false);
        if has_pending_spool {
            if let Ok(fed) = cfg.federation_client() {
                tokio::spawn(async move {
                    let drained = fed.drain_spool(&spool_path).await;
                    if drained > 0 {
                        info!("Drained {drained} pending memory summary item(s) to CT112");
                    }
                });
            }
        }
    }
    if cli.list_sessions {
        let sessions = config.read().list_sessions().join("\n");
        println!("{sessions}");
        return Ok(());
    }
    if let Some(model_id) = &cli.model {
        config.write().set_model(model_id)?;
    }
    if cli.no_stream {
        config.write().stream = false;
    }
    if cli.empty_session {
        config.write().empty_session()?;
    }
    if cli.save_session {
        config.write().set_save_session_this_time()?;
    }
    if cli.info {
        let info = config.read().info()?;
        println!("{info}");
        return Ok(());
    }
    if let Some(addr) = cli.serve {
        return serve::run(config, addr).await;
    }
    let is_repl = config.read().working_mode.is_repl();
    if cli.rebuild_rag {
        Config::rebuild_rag(&config, abort_signal.clone()).await?;
        if is_repl {
            return Ok(());
        }
    }
    if let Some(name) = &cli.macro_name {
        macro_execute(&config, name, text.as_deref(), abort_signal.clone()).await?;
        return Ok(());
    }
    if cli.execute && !is_repl {
        let _admission = admit_cli_inference()?;
        let input = create_input(&config, text, &cli.file, abort_signal.clone()).await?;
        shell_execute(&config, &SHELL, input, abort_signal.clone()).await?;
        return Ok(());
    }
    config.write().apply_prelude()?;
    match is_repl {
        false => {
            let _admission = admit_cli_inference()?;
            let mut input = create_input(&config, text, &cli.file, abort_signal.clone()).await?;
            input.use_embeddings(abort_signal.clone()).await?;
            start_directive(&config, input, cli.code, abort_signal).await
        }
        true => {
            if !*IS_STDOUT_TERMINAL {
                bail!("No TTY for REPL")
            }
            start_interactive(&config).await
        }
    }
}

#[async_recursion::async_recursion]
async fn start_directive(
    config: &GlobalConfig,
    input: Input,
    code_mode: bool,
    abort_signal: AbortSignal,
) -> Result<()> {
    let client = input.create_client()?;
    let extract_code = !*IS_STDOUT_TERMINAL && code_mode;
    config.write().before_chat_completion(&input)?;
    let (output, tool_results) = if !input.stream() || extract_code {
        call_chat_completions(
            &input,
            true,
            extract_code,
            client.as_ref(),
            abort_signal.clone(),
        )
        .await?
    } else {
        call_chat_completions_streaming(&input, client.as_ref(), abort_signal.clone()).await?
    };
    config
        .write()
        .after_chat_completion(&input, &output, &tool_results)?;

    if !tool_results.is_empty() {
        start_directive(
            config,
            input.merge_tool_results(output, tool_results),
            code_mode,
            abort_signal,
        )
        .await?;
    }

    config.write().exit_session()?;
    Ok(())
}

async fn start_interactive(config: &GlobalConfig) -> Result<()> {
    let mut repl: Repl = Repl::init(config)?;
    repl.run().await
}

#[async_recursion::async_recursion]
async fn shell_execute(
    config: &GlobalConfig,
    shell: &Shell,
    mut input: Input,
    abort_signal: AbortSignal,
) -> Result<()> {
    let client = input.create_client()?;
    config.write().before_chat_completion(&input)?;
    let (eval_str, _) =
        call_chat_completions(&input, false, true, client.as_ref(), abort_signal.clone()).await?;

    config
        .write()
        .after_chat_completion(&input, &eval_str, &[])?;
    if eval_str.is_empty() {
        bail!("No command generated");
    }
    if config.read().dry_run {
        config.read().print_markdown(&eval_str)?;
        return Ok(());
    }
    if *IS_STDOUT_TERMINAL {
        let options = ["execute", "revise", "describe", "copy", "quit"];
        let command = color_text(eval_str.trim(), nu_ansi_term::Color::Rgb(255, 165, 0));
        let first_letter_color = nu_ansi_term::Color::Cyan;
        let prompt_text = options
            .iter()
            .map(|v| format!("{}{}", color_text(&v[0..1], first_letter_color), &v[1..]))
            .collect::<Vec<String>>()
            .join(&dimmed_text(" | "));
        loop {
            println!("{command}");
            let answer_char =
                read_single_key(&['e', 'r', 'd', 'c', 'q'], 'e', &format!("{prompt_text}: "))?;

            match answer_char {
                'e' => {
                    debug!("{} {:?}", shell.cmd, [&shell.arg, &eval_str]);
                    let code = run_command(&shell.cmd, &[&shell.arg, &eval_str], None)?;
                    if code == 0 && config.read().save_shell_history {
                        let _ = append_to_shell_history(&shell.name, &eval_str, code);
                    }
                    process::exit(code);
                }
                'r' => {
                    let revision = Text::new("Enter your revision:").prompt()?;
                    let text = format!("{}\n{revision}", input.text());
                    input.set_text(text);
                    return shell_execute(config, shell, input, abort_signal.clone()).await;
                }
                'd' => {
                    let role = config.read().retrieve_role(EXPLAIN_SHELL_ROLE)?;
                    let input = Input::from_str(config, &eval_str, Some(role));
                    if input.stream() {
                        call_chat_completions_streaming(
                            &input,
                            client.as_ref(),
                            abort_signal.clone(),
                        )
                        .await?;
                    } else {
                        call_chat_completions(
                            &input,
                            true,
                            false,
                            client.as_ref(),
                            abort_signal.clone(),
                        )
                        .await?;
                    }
                    println!();
                    continue;
                }
                'c' => {
                    set_text(&eval_str)?;
                    println!("{}", dimmed_text("✓ Copied the command."));
                }
                _ => {}
            }
            break;
        }
    } else {
        println!("{eval_str}");
    }
    Ok(())
}

async fn create_input(
    config: &GlobalConfig,
    text: Option<String>,
    file: &[String],
    abort_signal: AbortSignal,
) -> Result<Input> {
    let input = if file.is_empty() {
        Input::from_str(config, &text.unwrap_or_default(), None)
    } else {
        Input::from_files_with_spinner(
            config,
            &text.unwrap_or_default(),
            file.to_vec(),
            None,
            abort_signal,
        )
        .await?
    };
    if input.is_empty() {
        bail!("No input");
    }
    Ok(input)
}

fn admit_cli_inference() -> Result<crate::resources::AdmissionGuard> {
    let ctrl = crate::resources::ResourceController::new(&Config::config_dir());
    ctrl.try_admit_inference()
        .map_err(|(_, msg)| anyhow!("{msg}"))
}

async fn try_daemon_resources_api(action: &str) -> Option<serde_json::Value> {
    let token = env::var("LIA_SESSION_TOKEN")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());
    let base_url = env::var("LIA_LOCAL_AI_URL")
        .ok()
        .map(|v| v.trim().trim_end_matches('/').to_string())
        .filter(|v| !v.is_empty())
        .or_else(|| token.as_ref().map(|_| "http://127.0.0.1:18080".to_string()))?;

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(3))
        .no_proxy()
        .build()
        .ok()?;
    let url = format!("{base_url}/v1/resources/{action}");
    let mut req = match action {
        "status" => client.get(&url),
        "reserve" => client.post(&url).json(&serde_json::json!({
            "owner": "cli",
            "reason": "cli_studio_mode",
        })),
        _ => client.post(&url).json(&serde_json::json!({})),
    };
    if let Some(tok) = token {
        req = req.header("x-lia-session-token", tok);
    }
    let resp = req.send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.json::<serde_json::Value>().await.ok()
}

fn setup_logger(is_serve: bool) -> Result<()> {
    let (log_level, log_path) = Config::log_config(is_serve)?;
    if log_level == LevelFilter::Off {
        return Ok(());
    }
    let crate_name = env!("CARGO_CRATE_NAME");
    let log_filter = match std::env::var(get_env_name("log_filter")) {
        Ok(v) => v,
        Err(_) => match is_serve {
            true => format!("{crate_name}::serve"),
            false => crate_name.into(),
        },
    };
    let config = ConfigBuilder::new()
        .add_filter_allow(log_filter)
        .set_time_format_custom(format_description!(
            "[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:3]Z"
        ))
        .set_thread_level(LevelFilter::Off)
        .build();
    match log_path {
        None => {
            SimpleLogger::init(log_level, config)?;
        }
        Some(log_path) => {
            ensure_parent_exists(&log_path)?;
            let log_file = std::fs::File::create(log_path)?;
            WriteLogger::init(log_level, config, log_file)?;
        }
    }
    Ok(())
}
