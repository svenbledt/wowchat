//! One realm server login: challenge, proof, realm list (RealmPacketHandler.scala).

use std::time::Duration;

use bytes::BytesMut;
use futures_util::StreamExt as _;
use tokio::io::AsyncWriteExt as _;
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_util::codec::FramedRead;
use tracing::{info, warn};

use super::packets::{self, CMD_AUTH_LOGON_CHALLENGE, CMD_AUTH_LOGON_PROOF, CMD_REALM_LIST};
use super::{RealmCodec, RealmError};
use crate::config::Config;
use crate::crypto::{hwid, srp::SrpClient};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const READ_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone)]
pub struct RealmSession {
    pub host: String,
    pub port: u16,
    pub realm_name: String,
    pub realm_id: u8,
    pub session_key: [u8; 40],
}

pub async fn login(cfg: &Config) -> Result<RealmSession, RealmError> {
    let wow = &cfg.wow;
    let (host, port) = (&wow.realmlist.host, wow.realmlist.port);
    info!("Connecting to realm server {host}:{port}");
    let stream = timeout(CONNECT_TIMEOUT, TcpStream::connect((host.as_str(), port)))
        .await
        .map_err(|_| {
            RealmError::Disconnected("Failed to connect to realm server! connection timed out".into())
        })??;
    stream.set_nodelay(true)?;
    let (read, mut write) = stream.into_split();
    let mut frames = FramedRead::new(read, RealmCodec::new(wow.expansion));

    info!("Connected! Sending account login information...");
    write
        .write_all(&packets::logon_challenge(wow, &hwid::configured(wow)))
        .await?;

    let mut srp = SrpClient::new();
    let mut state = 0;
    loop {
        let (id, body) = next(&mut frames).await?;
        match (id, state) {
            (CMD_AUTH_LOGON_CHALLENGE, 0) => {
                let c = packets::parse_challenge(&body)?;
                let proof = srp.step1(&wow.account, &wow.password, &c.b, &c.g, &c.n, &c.salt);
                let crc = packets::build_crc_hash(wow.realm_build, wow.platform);
                write
                    .write_all(&packets::logon_proof(&proof.a_pub, &proof.m1, &crc))
                    .await?;
            }
            (CMD_AUTH_LOGON_PROOF, 1) => {
                packets::check_proof(&body, &srp.expected_m2())?;
                info!(
                    "Successfully logged into realm server. Looking for realm {}",
                    wow.realmlist.name
                );
                write.write_all(&[CMD_REALM_LIST, 0, 0, 0, 0]).await?;
            }
            (CMD_REALM_LIST, 2) => {
                let list = packets::parse_realm_list(&body, wow.expansion);
                let realm = packets::pick_realm(&list, &wow.realmlist.name)?;
                let (host, port) = packets::split_address(&realm.address)?;
                return Ok(RealmSession {
                    host,
                    port,
                    realm_name: realm.name.clone(),
                    realm_id: realm.id,
                    session_key: srp.session_key(),
                });
            }
            _ => {
                info!("Received packet {id:04X} in unexpected logonState {state}");
                continue;
            }
        }
        state += 1;
    }
}

async fn next(
    frames: &mut FramedRead<tokio::net::tcp::OwnedReadHalf, RealmCodec>,
) -> Result<(u8, BytesMut), RealmError> {
    match timeout(READ_TIMEOUT, frames.next()).await {
        Err(_) => {
            warn!("Realm server sent nothing for {}s", READ_TIMEOUT.as_secs());
            Err(RealmError::Disconnected("realm server idle".into()))
        }
        Ok(None) => Err(RealmError::Disconnected("Disconnected from realm server!".into())),
        Ok(Some(frame)) => frame,
    }
}
