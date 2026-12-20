use std::{sync::Arc, time::Duration};

use rm_config::CONFIG;
use tokio::sync::oneshot;
use transmission_rpc::types::TorrentGetField;

use rm_shared::action::{Action, UpdateAction};

use crate::tui::ctx::CTX;

use super::TorrentAction;

pub async fn stats() {
    loop {
        let (stats_tx, stats_rx) = oneshot::channel();
        CTX.send_torrent_action(TorrentAction::GetSessionStats(stats_tx));

        match stats_rx.await.unwrap() {
            Ok(stats) => {
                CTX.send_update_action(UpdateAction::SessionStats(stats));
            }
            Err(err_message) => {
                CTX.send_update_action(UpdateAction::Error(err_message));
            }
        };

        tokio::time::sleep(Duration::from_secs(CONFIG.connection.stats_refresh)).await;
    }
}

pub async fn seed_limits() {
    // Unsupported or failing daemons would fail on every refresh; report once.
    let mut reported_error = false;

    loop {
        let (limits_tx, limits_rx) = oneshot::channel();
        CTX.send_torrent_action(TorrentAction::GetSessionSeedLimits(limits_tx));

        match limits_rx.await.unwrap() {
            Ok(limits) => {
                reported_error = false;
                if limits.store() {
                    CTX.send_action(Action::Render);
                }
            }
            Err(err_message) => {
                if !reported_error {
                    reported_error = true;
                    CTX.send_update_action(UpdateAction::Error(err_message));
                }
            }
        }

        tokio::time::sleep(Duration::from_secs(CONFIG.connection.torrents_refresh)).await;
    }
}

pub async fn free_space() {
    let download_dir = loop {
        let (sess_tx, sess_rx) = oneshot::channel();
        CTX.send_torrent_action(TorrentAction::GetSessionGet(sess_tx));
        match sess_rx.await.unwrap() {
            Ok(sess) => {
                break sess.download_dir.leak();
            }
            Err(err_message) => {
                CTX.send_update_action(UpdateAction::Error(err_message));
                tokio::time::sleep(Duration::from_secs(10)).await;
            }
        };
    };

    loop {
        let (space_tx, space_rx) = oneshot::channel();
        CTX.send_torrent_action(TorrentAction::GetFreeSpace(
            download_dir.to_string(),
            space_tx,
        ));

        match space_rx.await.unwrap() {
            Ok(free_space) => {
                CTX.send_update_action(UpdateAction::FreeSpace(Arc::new(free_space)));
            }
            Err(err_message) => {
                CTX.send_update_action(UpdateAction::Error(err_message));
            }
        }

        tokio::time::sleep(Duration::from_secs(CONFIG.connection.free_space_refresh)).await;
    }
}

pub async fn torrents() {
    loop {
        let fields = vec![
            TorrentGetField::Id,
            TorrentGetField::Name,
            TorrentGetField::IsFinished,
            TorrentGetField::IsStalled,
            TorrentGetField::PercentDone,
            TorrentGetField::UploadRatio,
            TorrentGetField::SizeWhenDone,
            TorrentGetField::Eta,
            TorrentGetField::RateUpload,
            TorrentGetField::RateDownload,
            TorrentGetField::Status,
            TorrentGetField::DownloadDir,
            TorrentGetField::UploadedEver,
            TorrentGetField::ActivityDate,
            TorrentGetField::AddedDate,
            TorrentGetField::PeersConnected,
            TorrentGetField::Error,
            TorrentGetField::ErrorString,
            TorrentGetField::Labels,
            TorrentGetField::FileStats,
            TorrentGetField::SeedRatioLimit,
            TorrentGetField::SeedRatioMode,
            TorrentGetField::SeedIdleLimit,
            TorrentGetField::SeedIdleMode,
        ];
        let (torrents_tx, torrents_rx) = oneshot::channel();
        CTX.send_torrent_action(TorrentAction::GetTorrents(fields, torrents_tx));

        match torrents_rx.await.unwrap() {
            Ok(torrents) => {
                CTX.send_update_action(UpdateAction::UpdateTorrents(torrents));
            }
            Err(err_message) => {
                CTX.send_update_action(UpdateAction::Error(err_message));
            }
        };

        tokio::time::sleep(Duration::from_secs(CONFIG.connection.torrents_refresh)).await;
    }
}
