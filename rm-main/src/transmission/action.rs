use std::sync::Arc;

use intuitils::error_message::ErrorMessage;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::oneshot::Sender;
use transmission_rpc::types::{
    FreeSpace, Id, SessionGet, SessionSetArgs, SessionStats, Torrent, TorrentAction as RPCAction,
    TorrentAddArgs, TorrentGetField, TorrentSetArgs,
};
use transmission_rpc::TransClient;

use rm_shared::action::UpdateAction;

use super::seed_limits::{SeedLimitsClient, SessionSeedLimits};

const FAILED_TO_COMMUNICATE: &str = "Failed to communicate with Transmission";

pub enum TorrentAction {
    // Add a torrent with this Magnet/URL, Directory, Label (Category)
    Add(String, Option<String>, Option<String>),
    // Stop Torrents with these given IDs
    Stop(Vec<Id>),
    // Start Torrents with these given IDs
    Start(Vec<Id>),
    // Torrent ID, Directory to move to
    Move(Vec<Id>, String),
    // Torrent ID, Current name, Name to change to
    Rename(Id, String, String),
    // Torrent ID, Category to set
    ChangeCategory(Vec<Id>, String),
    // Delete Torrents with these given IDs (without files)
    DelWithoutFiles(Vec<Id>),
    // Delete Torrents with these given IDs (with files)
    DelWithFiles(Vec<Id>),
    // Set various properties to Torrents with these given IDs
    SetArgs(Box<TorrentSetArgs>, Option<Vec<Id>>),
    // Set seeding limits of Torrents with these given IDs, reporting to the status task
    SetSeedLimits(Box<TorrentSetArgs>, Vec<Id>),
    // Get the session-wide seeding limits
    GetSessionSeedLimits(Sender<Result<SessionSeedLimits, Box<ErrorMessage>>>),
    // Set the session-wide seeding limits, reporting to the status task
    SetSessionSeedLimits(Box<SessionSetArgs>),
    // Get info about current Transmission session
    GetSessionGet(Sender<Result<SessionGet, Box<ErrorMessage>>>),
    // Get info about current Transmission session statistics
    GetSessionStats(Sender<Result<Arc<SessionStats>, Box<ErrorMessage>>>),
    // Get info about available space on the disk
    GetFreeSpace(String, Sender<Result<FreeSpace, Box<ErrorMessage>>>),
    // Get info about all Torrents with these given Fields.
    GetTorrents(
        Vec<TorrentGetField>,
        Sender<Result<Vec<Torrent>, Box<ErrorMessage>>>,
    ),
    // Get info about specific torrents with these given IDs
    GetTorrentsById(Vec<Id>, Sender<Result<Vec<Torrent>, Box<ErrorMessage>>>),
}

pub async fn action_handler(
    mut client: TransClient,
    mut trans_rx: UnboundedReceiver<TorrentAction>,
    update_tx: UnboundedSender<UpdateAction>,
) {
    let mut seed_limits_client = SeedLimitsClient::default();

    while let Some(action) = trans_rx.recv().await {
        match action {
            TorrentAction::Add(ref url, directory, label) => {
                let formatted = {
                    if url.starts_with("www") {
                        format!("https://{url}")
                    } else {
                        url.to_string()
                    }
                };

                let label = label.map(|label| vec![label]);

                let args = TorrentAddArgs {
                    filename: Some(formatted),
                    download_dir: directory,
                    labels: label,
                    ..Default::default()
                };
                match client.torrent_add(args).await {
                    Ok(_) => {
                        update_tx.send(UpdateAction::StatusTaskSuccess).unwrap();
                    }
                    Err(err) => {
                        let msg = format!("Failed to add torrent with URL/Path: \"{url}\"");
                        tracing::error!("{msg}");
                        let err_message = ErrorMessage::new(FAILED_TO_COMMUNICATE, msg, err);
                        update_tx
                            .send(UpdateAction::Error(Box::new(err_message)))
                            .unwrap();
                        update_tx.send(UpdateAction::StatusTaskFailure).unwrap();
                    }
                }
            }
            TorrentAction::Stop(ids) => {
                match client.torrent_action(RPCAction::Stop, ids.clone()).await {
                    Ok(_) => tracing::info!("Stopping torrent, IDs={:?}", ids),
                    Err(err) => {
                        let msg = format!("Failed to stop torrents with these IDs: {:?}", ids);
                        tracing::error!("{msg}");
                        let err_message = ErrorMessage::new(FAILED_TO_COMMUNICATE, msg, err);
                        update_tx
                            .send(UpdateAction::Error(Box::new(err_message)))
                            .unwrap();
                    }
                }
            }
            TorrentAction::Start(ids) => {
                match client.torrent_action(RPCAction::Start, ids.clone()).await {
                    Ok(_) => tracing::info!("Starting torrent, IDs={:?}", ids),
                    Err(err) => {
                        let msg = format!("Failed to start torrents with these IDs: {:?}", ids);
                        tracing::error!("{msg}");
                        let err_message = ErrorMessage::new(FAILED_TO_COMMUNICATE, msg, err);
                        update_tx
                            .send(UpdateAction::Error(Box::new(err_message)))
                            .unwrap();
                    }
                }
            }
            TorrentAction::DelWithFiles(ids) => {
                match client.torrent_remove(ids.clone(), true).await {
                    Ok(_) => update_tx.send(UpdateAction::StatusTaskSuccess).unwrap(),
                    Err(err) => {
                        let msg = format!("Failed to remove torrents with these IDs: {:?}", ids);
                        tracing::error!("{msg}");
                        let err_message = ErrorMessage::new(FAILED_TO_COMMUNICATE, msg, err);
                        update_tx
                            .send(UpdateAction::Error(Box::new(err_message)))
                            .unwrap();
                        update_tx.send(UpdateAction::StatusTaskFailure).unwrap();
                    }
                }
            }
            TorrentAction::DelWithoutFiles(ids) => {
                match client.torrent_remove(ids.clone(), false).await {
                    Ok(_) => update_tx.send(UpdateAction::StatusTaskSuccess).unwrap(),
                    Err(err) => {
                        let msg = format!("Failed to remove torrents with these IDs: {:?}", ids);
                        tracing::error!("{msg}");
                        let err_message = ErrorMessage::new(FAILED_TO_COMMUNICATE, msg, err);
                        update_tx
                            .send(UpdateAction::Error(Box::new(err_message)))
                            .unwrap();
                        update_tx.send(UpdateAction::StatusTaskFailure).unwrap();
                    }
                }
            }
            TorrentAction::SetArgs(args, ids) => {
                match client.torrent_set(*args, ids.clone()).await {
                    Ok(_) => (),
                    Err(err) => {
                        let msg = format!(
                            "Failed to set some properties to torrents with these IDs: {:?}",
                            ids
                        );
                        tracing::error!("{msg}");
                        let err_message = ErrorMessage::new(FAILED_TO_COMMUNICATE, msg, err);
                        update_tx
                            .send(UpdateAction::Error(Box::new(err_message)))
                            .unwrap();
                    }
                }
            }
            TorrentAction::SetSeedLimits(args, ids) => {
                match client.torrent_set(*args, Some(ids.clone())).await {
                    Ok(_) => update_tx.send(UpdateAction::StatusTaskSuccess).unwrap(),
                    Err(err) => {
                        let msg = format!(
                            "Failed to set seeding limits of torrents with these IDs: {ids:?}"
                        );
                        tracing::error!("{msg}");
                        let err_message = ErrorMessage::new(FAILED_TO_COMMUNICATE, msg, err);
                        update_tx
                            .send(UpdateAction::Error(Box::new(err_message)))
                            .unwrap();
                        update_tx.send(UpdateAction::StatusTaskFailure).unwrap();
                    }
                }
            }
            TorrentAction::GetSessionSeedLimits(sender) => match seed_limits_client.fetch().await {
                Ok(limits) => {
                    let _ = sender.send(Ok(limits));
                }
                Err(err) => {
                    let msg = "Failed to get global seeding limits";
                    tracing::error!("{msg}: {err}");
                    let err_message = ErrorMessage::new(FAILED_TO_COMMUNICATE, msg, err);
                    let _ = sender.send(Err(Box::new(err_message)));
                }
            },
            TorrentAction::SetSessionSeedLimits(args) => match client.session_set(*args).await {
                Ok(_) => {
                    // Read the limits back so the table shows them right away.
                    match seed_limits_client.fetch().await {
                        Ok(limits) => {
                            limits.store();
                        }
                        Err(err) => {
                            tracing::error!("Failed to re-read global seeding limits: {err}")
                        }
                    }
                    update_tx.send(UpdateAction::StatusTaskSuccess).unwrap();
                }
                Err(err) => {
                    let msg = "Failed to set global seeding limits";
                    tracing::error!("{msg}");
                    let err_message = ErrorMessage::new(FAILED_TO_COMMUNICATE, msg, err);
                    update_tx
                        .send(UpdateAction::Error(Box::new(err_message)))
                        .unwrap();
                    update_tx.send(UpdateAction::StatusTaskFailure).unwrap();
                }
            },
            TorrentAction::GetSessionGet(sender) => match client.session_get().await {
                Ok(session_get) => {
                    sender.send(Ok(session_get.arguments)).unwrap();
                }
                Err(err) => {
                    let msg = "Failed to get session data";
                    tracing::error!("{msg}");
                    let err_message = ErrorMessage::new(FAILED_TO_COMMUNICATE, msg, err);
                    sender.send(Err(Box::new(err_message))).unwrap();
                }
            },
            TorrentAction::Move(ids, new_directory) => {
                if let Err(err) = client
                    .torrent_set_location(ids, new_directory.clone(), Some(true))
                    .await
                {
                    let msg = format!("Failed to move torrent to new directory:\n{new_directory}");
                    tracing::error!("{msg}");
                    let err_message = ErrorMessage::new(FAILED_TO_COMMUNICATE, msg, err);
                    update_tx
                        .send(UpdateAction::Error(Box::new(err_message)))
                        .unwrap();
                }
            }
            TorrentAction::GetSessionStats(sender) => match client.session_stats().await {
                Ok(stats) => sender.send(Ok(Arc::new(stats.arguments))).unwrap(),
                Err(err) => {
                    let msg = "Failed to get session stats";
                    tracing::error!("{msg}");
                    let err_message = ErrorMessage::new(FAILED_TO_COMMUNICATE, msg, err);
                    sender.send(Err(Box::new(err_message))).unwrap();
                }
            },
            TorrentAction::GetFreeSpace(path, sender) => match client.free_space(path).await {
                Ok(free_space) => sender.send(Ok(free_space.arguments)).unwrap(),
                Err(err) => {
                    let msg = "Failed to get free space info";
                    tracing::error!("{msg}");
                    let err_message = ErrorMessage::new(FAILED_TO_COMMUNICATE, msg, err);
                    sender.send(Err(Box::new(err_message))).unwrap();
                }
            },
            TorrentAction::GetTorrents(fields, sender) => {
                match client.torrent_get(Some(fields), None).await {
                    Ok(torrents) => sender.send(Ok(torrents.arguments.torrents)).unwrap(),
                    Err(err) => {
                        let msg = "Failed to fetch torrent data";
                        tracing::error!("{msg}");
                        let err_message = ErrorMessage::new(FAILED_TO_COMMUNICATE, msg, err);
                        sender.send(Err(Box::new(err_message))).unwrap();
                    }
                }
            }
            TorrentAction::GetTorrentsById(ids, sender) => {
                match client.torrent_get(None, Some(ids.clone())).await {
                    Ok(torrents) => {
                        // TODO: log using tracing in case of an error.
                        let _ = sender.send(Ok(torrents.arguments.torrents));
                    }
                    Err(err) => {
                        let msg = format!("Failed to fetch torrents with these IDs: {:?}", ids);
                        tracing::error!("{msg}");
                        let err_message = ErrorMessage::new(FAILED_TO_COMMUNICATE, msg, err);
                        sender.send(Err(Box::new(err_message))).unwrap();
                    }
                }
            }
            TorrentAction::ChangeCategory(ids, category) => {
                let labels = if category.is_empty() {
                    vec![]
                } else {
                    vec![category]
                };
                let args = TorrentSetArgs::default().labels(labels);
                match client.torrent_set(args, Some(ids)).await {
                    Ok(_) => update_tx.send(UpdateAction::StatusTaskSuccess).unwrap(),
                    Err(err) => {
                        let msg = "Failed to set category";
                        tracing::error!("{msg}");
                        let err_message = ErrorMessage::new(FAILED_TO_COMMUNICATE, msg, err);
                        update_tx
                            .send(UpdateAction::Error(Box::new(err_message)))
                            .unwrap();
                        update_tx.send(UpdateAction::StatusTaskFailure).unwrap();
                    }
                }
            }
            TorrentAction::Rename(id, current_name, new_name) => {
                match client
                    .torrent_rename_path(vec![id], current_name, new_name)
                    .await
                {
                    Ok(_) => update_tx.send(UpdateAction::StatusTaskSuccess).unwrap(),
                    Err(err) => {
                        let msg = "Failed to rename a torrent";
                        tracing::error!("{msg}");
                        let err_message = ErrorMessage::new(FAILED_TO_COMMUNICATE, msg, err);
                        update_tx
                            .send(UpdateAction::Error(Box::new(err_message)))
                            .unwrap();
                        update_tx.send(UpdateAction::StatusTaskFailure).unwrap();
                    }
                }
            }
        }
    }
}
