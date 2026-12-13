//! ACP agent server implementation.

use std::sync::Arc;

use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::schema::{
    AgentCapabilities, CancelNotification, CloseSessionRequest, Implementation, InitializeRequest,
    InitializeResponse, ListSessionsRequest, LoadSessionRequest, NewSessionRequest,
    PromptCapabilities, PromptRequest, ResumeSessionRequest, SessionCapabilities,
    SessionCloseCapabilities, SessionId, SessionListCapabilities, SessionNotification,
    SessionResumeCapabilities, SetSessionConfigOptionRequest, SetSessionModeRequest,
};
use agent_client_protocol::{Agent, Client as AcpClient, Stdio};
use pled_harness_client::ClientOptions;
use pled_harness_types::Config;

use crate::commands::available_commands_update;
use crate::config_options::config_options_caps;
use crate::error::AcpError;
use crate::session::SessionManager;

/// Runs the ACP agent server over stdio until EOF or disconnect.
pub async fn run_server(client_opts: ClientOptions, _config: Config) -> Result<(), AcpError> {
    // Image bytes live in the daemon's shared store; replayed images are read from it.
    pled_harness_image::store::init(client_opts.paths.images_dir());
    let session_mgr = Arc::new(SessionManager::new(client_opts));

    let mgr_init = Arc::clone(&session_mgr);
    let mgr_new = Arc::clone(&session_mgr);
    let mgr_load = Arc::clone(&session_mgr);
    let mgr_resume = Arc::clone(&session_mgr);
    let mgr_prompt = Arc::clone(&session_mgr);
    let mgr_set_mode = Arc::clone(&session_mgr);
    let mgr_set_config = Arc::clone(&session_mgr);
    let mgr_list = Arc::clone(&session_mgr);
    let mgr_close = Arc::clone(&session_mgr);
    let mgr_cancel = Arc::clone(&session_mgr);

    Agent
        .v1()
        .name("pled")
        .on_receive_request(
            async move |init: InitializeRequest, responder, _cx| {
                mgr_init.set_config_caps(config_options_caps(&init.client_capabilities));
                let response = InitializeResponse::new(init.protocol_version)
                    .agent_capabilities(
                        AgentCapabilities::new()
                            .load_session(true)
                            .prompt_capabilities(
                                PromptCapabilities::new().image(true).embedded_context(true),
                            )
                            .session_capabilities(
                                SessionCapabilities::new()
                                    .resume(SessionResumeCapabilities::new())
                                    .list(SessionListCapabilities::new())
                                    .close(SessionCloseCapabilities::new()),
                            ),
                    )
                    .agent_info(
                        Implementation::new("pled", pled_harness_config::APP_VERSION)
                            .title("Pled Harness"),
                    );
                responder.respond(response)
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |req: NewSessionRequest, responder, cx| match mgr_new.new_session(req).await
            {
                Ok(resp) => {
                    let session_id = resp.session_id.clone();
                    responder.respond(resp)?;
                    announce_commands(&cx, session_id)
                }
                Err(e) => responder.respond_with_internal_error(e.to_string()),
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |req: LoadSessionRequest, responder, cx| {
                let session_id = req.session_id.clone();
                match mgr_load.load_session(req, &cx).await {
                    Ok(resp) => {
                        responder.respond(resp)?;
                        announce_commands(&cx, session_id)
                    }
                    Err(e) => responder.respond_with_internal_error(e.to_string()),
                }
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |req: ResumeSessionRequest, responder, cx| {
                let session_id = req.session_id.clone();
                match mgr_resume.resume_session(req, &cx).await {
                    Ok(resp) => {
                        responder.respond(resp)?;
                        announce_commands(&cx, session_id)
                    }
                    Err(e) => responder.respond_with_internal_error(e.to_string()),
                }
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |req: PromptRequest, responder, cx| {
                let session_mgr = Arc::clone(&mgr_prompt);
                let cx_clone = cx.clone();
                cx.spawn(async move {
                    session_mgr.handle_prompt(req, responder, cx_clone).await;
                    Ok(())
                })
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |req: SetSessionModeRequest, responder, _cx| match mgr_set_mode
                .set_mode(req)
                .await
            {
                Ok(resp) => responder.respond(resp),
                Err(e) => responder.respond_with_internal_error(e.to_string()),
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |req: SetSessionConfigOptionRequest, responder, _cx| match mgr_set_config
                .set_config_option(req)
                .await
            {
                Ok(resp) => responder.respond(resp),
                Err(e) => responder.respond_with_internal_error(e.to_string()),
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |req: ListSessionsRequest, responder, _cx| match mgr_list
                .list_sessions(req)
                .await
            {
                Ok(resp) => responder.respond(resp),
                Err(e) => responder.respond_with_internal_error(e.to_string()),
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |req: CloseSessionRequest, responder, _cx| match mgr_close
                .close_session(req)
                .await
            {
                Ok(resp) => responder.respond(resp),
                Err(e) => responder.respond_with_internal_error(e.to_string()),
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_notification(
            async move |notif: CancelNotification, _cx| {
                mgr_cancel.handle_cancel(notif).await;
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .connect_to(Stdio::new())
        .await
        .map_err(AcpError::Protocol)
}

/// Sends the slash commands once the client knows the session: after the
/// `session/new` / `load` / `resume` response, which is queued before it.
fn announce_commands(
    cx: &ConnectionTo<AcpClient>,
    session_id: SessionId,
) -> Result<(), agent_client_protocol::Error> {
    cx.send_notification(SessionNotification::new(
        session_id,
        available_commands_update(),
    ))
}
