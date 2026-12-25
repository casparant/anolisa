//! Stage provider session selection without replaying the Shell transcript.

use super::panel::{
    core_adapter, render_session_error, render_unavailable, session_management_idle,
    workspace_scope,
};
use crate::runtime::prelude::*;
use crate::slash::panel::render_notice_panel;

pub(super) fn select_session<W: Write>(
    session_id: &str,
    blocks: &[CommandBlock],
    adapter: &AdapterInstance,
    state: &mut InlineState,
    output: &mut W,
) -> std::io::Result<()> {
    select_session_in_scope(&workspace_scope(blocks), session_id, adapter, state, output)
}

pub(super) fn select_session_in_scope<W: Write>(
    workspace: &str,
    session_id: &str,
    adapter: &AdapterInstance,
    state: &mut InlineState,
    output: &mut W,
) -> std::io::Result<()> {
    if !session_management_idle(state) {
        return render_notice_panel(
            output,
            state.i18n().t(MessageId::SessionErrorTitle),
            vec![state.i18n().t(MessageId::SessionBusyBody).to_string()],
            None,
        );
    }
    let selected = match adapter {
        AdapterInstance::Agy(agy) => {
            if !agy.select(session_id) {
                return render_notice_panel(
                    output,
                    state.i18n().t(MessageId::SessionErrorTitle),
                    vec!["Expected an agy conversation UUID. Run agy conversations list.".into()],
                    None,
                );
            }
            session_id.to_owned()
        }
        _ => {
            let Some(core) = core_adapter(adapter) else {
                return render_unavailable(state, output);
            };
            match core.select_session(workspace, session_id) {
                Ok(summary) => summary.session_id,
                Err(error) => return render_session_error(state, output, &error),
            }
        }
    };
    render_notice_panel(
        output,
        state.i18n().t(MessageId::SessionSelectedTitle),
        vec![state
            .i18n()
            .format(MessageId::SessionSelectedBody, &[("id", &selected)])],
        Some(state.i18n().t(MessageId::SessionEvidenceNotRestoredBody)),
    )
}
