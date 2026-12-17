use crate::Result;
use did_chat_core::{Chat, VerificationAction};
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, Write},
    sync::mpsc,
    time::Duration,
};

fn emit(value: Value) -> Result<()> {
    let mut out = io::stdout().lock();
    writeln!(out, "{value}")?;
    out.flush()?;
    Ok(())
}

pub async fn interactive(chat: &Chat, peer: &str, device: Option<&str>) -> Result<Value> {
    let flow = chat.request_verification(peer, device).await?;
    emit(
        json!({"status":"verification_started","peer":peer,"flow_id":flow,
        "instructions":"Keep this process open. Commands: start-sas, accept-sas, confirm-matching-emoji, cancel. Confirm only after human comparison on both clients."}),
    )?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in io::stdin().lock().lines() {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut previous = Value::Null;
    loop {
        chat.sync_once(500).await?;
        let state = chat.verification_status(peer, &flow).await?;
        let value = json!({"status":"verification_state","flow_id":flow,"ready":state.ready,
            "done":state.done,"cancelled":state.cancelled,"emojis":state.emojis});
        if value != previous {
            emit(value.clone())?;
            previous = value;
        }
        if state.done {
            return Ok(json!({"status":"verified","flow_id":flow}));
        }
        if state.cancelled {
            return Ok(json!({"status":"cancelled","flow_id":flow}));
        }
        match rx.try_recv() {
            Ok(Ok(line)) => {
                let action = match line.trim() {
                    "start-sas" => VerificationAction::StartSas,
                    "accept-sas" => VerificationAction::AcceptSas,
                    "confirm-matching-emoji" if !state.emojis.is_empty() => {
                        VerificationAction::ConfirmMatchingEmoji
                    }
                    "cancel" => VerificationAction::Cancel,
                    _ => {
                        emit(
                            json!({"status":"action_rejected","reason":"unsupported_or_not_ready"}),
                        )?;
                        continue;
                    }
                };
                let cancel = matches!(action, VerificationAction::Cancel);
                chat.verify(peer, &flow, action).await?;
                if cancel {
                    return Ok(json!({"status":"cancelled","flow_id":flow}));
                }
            }
            Ok(Err(_)) | Err(mpsc::TryRecvError::Disconnected) => {
                chat.verify(peer, &flow, VerificationAction::Cancel).await?;
                return Ok(json!({"status":"cancelled","reason":"stdin_closed","flow_id":flow}));
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}
