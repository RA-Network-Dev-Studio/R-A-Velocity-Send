//! Discovery, probing, presence and favorites.

use super::{CommandError, Device, Engine, Event, Msg};
use crate::discovery::{
    self, DeviceChannel, DeviceIdentity, DiscoveredDevice, DiscoveryConfig, DiscoveryEvent,
    HttpChannel, Outbound,
};
use crate::http::client::LsHttpClientV2;
use crate::http::dto_v2::RegisterDtoV2;
use crate::model::discovery::{ProtocolType, PROTOCOL_VERSION_V2};
use crate::multicast::MulticastDevice;
use crate::storage::{Favorite, Persisted};
use crate::util::interface::{local_interface_addresses, InterfaceFilter};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};

/// Generous enough for VPN links, unlike the subnet scan timeout.
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
const DISCOVERY_EVENT_CAPACITY: usize = 512;
const SCAN_GRACE: Duration = Duration::from_secs(1);

impl Engine {
    pub(super) fn protocol(&self) -> ProtocolType {
        match self.snapshot.settings.https {
            true => ProtocolType::Https,
            false => ProtocolType::Http,
        }
    }

    /// The port peers should connect to.
    fn announced_port(&self) -> u16 {
        match &self.server {
            Some(server) => server.port(),
            None => self.snapshot.settings.port,
        }
    }

    pub(super) fn register_dto(&self) -> RegisterDtoV2 {
        let settings = &self.snapshot.settings;
        RegisterDtoV2 {
            alias: settings.alias.clone(),
            version: PROTOCOL_VERSION_V2.to_string(),
            device_model: settings.device_model.clone(),
            device_type: Some(settings.device_type.wire()),
            fingerprint: self.snapshot.fingerprint.clone(),
            port: self.announced_port(),
            protocol: self.protocol(),
            download: false,
        }
    }

    fn interface_filter(&self) -> InterfaceFilter {
        InterfaceFilter {
            whitelist: self.snapshot.settings.network_whitelist.clone(),
            blacklist: self.snapshot.settings.network_blacklist.clone(),
        }
    }

    pub(super) fn refresh_local_ips(&mut self) {
        // Keeps the last answer if the interfaces cannot be listed.
        if let Ok(interfaces) = crate::util::interface::local_interfaces(&self.interface_filter()) {
            self.snapshot.local_ips = interfaces.addresses;
        }
    }

    pub(super) async fn start_discovery(&mut self) {
        let dto = self.register_dto();
        let tls = self.identity.tls_config();
        let settings = &self.snapshot.settings;
        let (event_tx, event_rx) = mpsc::channel(DISCOVERY_EVENT_CAPACITY);
        let (stop_tx, stop_rx) = oneshot::channel();
        let config = DiscoveryConfig {
            group: settings.multicast_group,
            group_v6: settings.multicast_group_v6,
            port: settings.port,
            interface_filter: self.interface_filter(),
            device: MulticastDevice {
                alias: dto.alias,
                version: dto.version,
                device_model: dto.device_model,
                device_type: dto.device_type,
                fingerprint: dto.fingerprint,
                port: dto.port,
                protocol: dto.protocol,
                download: dto.download,
            },
            identity: DeviceIdentity {
                cert_pem: tls.cert,
                private_key_pem: tls.private_key,
            },
            timeout: Duration::from_millis(settings.discovery_timeout_ms),
            event_tx: Some(event_tx),
        };
        let handle = discovery::start(config, stop_rx).await;
        if let Some(error) = handle.multicast_error() {
            tracing::warn!("multicast discovery unavailable: {error:#}");
        }
        handle.set_answer_announcements(self.server.is_some());
        self.discovery = Some(Arc::new(handle));
        self.discovery_stop = Some(stop_tx);
        self.discovery_rx = Some(event_rx);
    }

    pub(super) async fn stop_discovery(&mut self) {
        self.discovery_rx = None;
        if let Some(stop) = self.discovery_stop.take() {
            let _ = stop.send(());
        }
        if let Some(discovery) = self.discovery.take() {
            discovery.wait_stopped().await;
        }
    }

    pub(super) fn refresh_devices(&mut self) {
        self.probe_favorites();
        let Some(discovery) = self.discovery.clone() else {
            return;
        };
        let addresses = local_interface_addresses(&self.interface_filter()).unwrap_or_default();
        let port = self.snapshot.settings.port;
        let protocol = self.protocol();
        self.track_scan(async move {
            // Scans only when neither multicast nor a known device answers.
            let result = discovery
                .discover_staged(Vec::new(), addresses, port, protocol, SCAN_GRACE)
                .await;
            if let Err(error) = result {
                tracing::warn!("discovery failed: {error}");
            }
        });
    }

    pub(super) fn scan_network(&mut self) {
        let Some(discovery) = self.discovery.clone() else {
            return;
        };
        let addresses = local_interface_addresses(&self.interface_filter()).unwrap_or_default();
        let port = self.snapshot.settings.port;
        let protocol = self.protocol();
        self.track_scan(async move {
            let scans = addresses.into_iter().map(|address| {
                let discovery = discovery.clone();
                async move {
                    if let Err(error) = discovery.scan_subnet(address, port, protocol).await {
                        tracing::warn!("subnet scan of {address} failed: {error}");
                    }
                }
            });
            futures_util::future::join_all(scans).await;
        });
    }

    /// Runs discovery work, with `Snapshot::scanning` set until it ends.
    fn track_scan(&mut self, work: impl std::future::Future<Output = ()> + Send + 'static) {
        self.scans += 1;
        self.snapshot.scanning = true;
        let msgs = self.msg_tx.clone();
        tokio::spawn(async move {
            // Its own task, so that the end is reported even if it panics.
            let _ = tokio::spawn(work).await;
            let _ = msgs.send(Msg::ScanFinished).await;
        });
    }

    pub(super) fn on_scan_finished(&mut self) {
        self.scans = self.scans.saturating_sub(1);
        self.snapshot.scanning = self.scans > 0;
    }

    pub(super) fn probe_favorites(&mut self) {
        let targets: Vec<(String, u16)> = self
            .snapshot
            .favorites
            .devices
            .iter()
            .map(|f| (f.ip.clone(), f.port))
            .collect();
        for (host, port) in targets {
            self.probe(host, port, None, false);
        }
    }

    pub(super) fn probe(
        &mut self,
        host: String,
        port: u16,
        protocol: Option<ProtocolType>,
        manual: bool,
    ) {
        let protocols = match protocol {
            Some(protocol) => vec![protocol],
            // Presence and favorite probes never downgrade on their own.
            None if manual => vec![ProtocolType::Https, ProtocolType::Http],
            None => vec![self.protocol()],
        };
        let dto = self.register_dto();
        let tls = self.identity.tls_config();
        let msgs = self.msg_tx.clone();
        tokio::spawn(async move {
            let mut result = Err("no protocol to try".to_string());
            for protocol in protocols {
                result = register(&tls.private_key, &tls.cert, &host, port, protocol, &dto).await;
                if result.is_ok() {
                    break;
                }
            }
            let _ = msgs.send(Msg::Probed { result, manual }).await;
        });
    }

    pub(super) fn on_probed(&mut self, result: Result<Device, String>, manual: bool) {
        match result {
            Ok(device) => self.upsert_device(device),
            Err(error) if manual => {
                self.emit(Event::CommandFailed(CommandError::Network(error)));
            }
            Err(error) => tracing::debug!("probe failed: {error}"),
        }
    }

    pub(super) fn on_discovery_event(&mut self, event: DiscoveryEvent) {
        match event {
            DiscoveryEvent::Discovered { device } | DiscoveryEvent::Updated { device } => {
                // `Updated` is also emitted when a request to the device failed.
                let failed = self
                    .discovery
                    .as_ref()
                    .and_then(|d| d.device_by_fingerprint(&device.fingerprint))
                    .and_then(|d| d.channels.get(&device.channel).map(|c| c.outbound))
                    .is_some_and(|outbound| matches!(outbound, Outbound::Failed(_)));
                if failed {
                    return;
                }
                let Some(channel) = device.http().cloned() else {
                    return;
                };
                self.upsert_device(Device {
                    fingerprint: device.fingerprint,
                    alias: device.alias,
                    version: device.version,
                    device_model: device.device_model,
                    device_type: device.device_type,
                    host: channel.host,
                    port: channel.port,
                    protocol: channel.protocol,
                    favorite: false,
                });
            }
            DiscoveryEvent::Unreachable { device, error } => {
                tracing::debug!("{} is unreachable: {error}", device.alias);
            }
            DiscoveryEvent::MulticastFailed => {
                tracing::warn!("multicast sockets failed; refresh still works over HTTP");
            }
        }
    }

    /// Records a device that reached our server.
    pub(super) async fn observe_inbound(&mut self, info: RegisterDtoV2, host: String) {
        if let Some(discovery) = &self.discovery {
            discovery
                .observe_inbound(DiscoveredDevice {
                    alias: info.alias,
                    version: info.version,
                    device_model: info.device_model,
                    device_type: info.device_type,
                    fingerprint: info.fingerprint,
                    channel: DeviceChannel::Http(HttpChannel {
                        host,
                        port: info.port,
                        protocol: info.protocol,
                    }),
                    download: info.download,
                })
                .await;
        }
    }

    fn upsert_device(&mut self, mut device: Device) {
        if device.fingerprint == self.snapshot.fingerprint {
            return;
        }
        self.last_seen
            .insert(device.fingerprint.clone(), Instant::now());
        self.refresh_favorite(&device);
        device.favorite = self.snapshot.favorites.get(&device.fingerprint).is_some();
        let existing = self
            .snapshot
            .devices
            .iter_mut()
            .find(|d| d.fingerprint == device.fingerprint);
        match existing {
            Some(existing) if *existing == device => {}
            Some(existing) => {
                *existing = device.clone();
                self.emit(Event::DeviceUpdated(device));
            }
            None => {
                self.snapshot.devices.push(device.clone());
                self.emit(Event::DeviceDiscovered(device));
            }
        }
    }

    /// Follows a favorite to its new address. Only for TLS peers, whose
    /// identity cannot be claimed by another device.
    fn refresh_favorite(&mut self, device: &Device) {
        if device.protocol != ProtocolType::Https {
            return;
        }
        let Some(old) = self.snapshot.favorites.get(&device.fingerprint) else {
            return;
        };
        let new = Favorite {
            alias: match old.custom_alias {
                true => old.alias.clone(),
                false => device.alias.clone(),
            },
            ip: device.host.clone(),
            port: device.port,
            ..old.clone()
        };
        if new != *old {
            self.snapshot.favorites.upsert(new);
            if let Err(error) = self.snapshot.favorites.save(&self.paths.data_dir) {
                tracing::warn!("cannot save favorites: {error}");
            }
        }
    }

    pub(super) fn mark_favorites(&mut self) {
        for device in &mut self.snapshot.devices {
            device.favorite = self.snapshot.favorites.get(&device.fingerprint).is_some();
        }
    }

    /// Probes known devices and drops the ones that stopped answering.
    pub(super) fn check_presence(&mut self) {
        let ttl = self.options.device_ttl;
        let last_seen = &self.last_seen;
        let lost: Vec<String> = self
            .snapshot
            .devices
            .iter()
            .filter(|d| {
                last_seen
                    .get(&d.fingerprint)
                    .is_none_or(|seen| seen.elapsed() > ttl)
            })
            .map(|d| d.fingerprint.clone())
            .collect();
        for fingerprint in lost {
            self.snapshot
                .devices
                .retain(|d| d.fingerprint != fingerprint);
            self.last_seen.remove(&fingerprint);
            self.emit(Event::DeviceLost { fingerprint });
        }
        let targets: Vec<(String, u16, ProtocolType)> = self
            .snapshot
            .devices
            .iter()
            .map(|d| (d.host.clone(), d.port, d.protocol))
            .collect();
        for (host, port, protocol) in targets {
            self.probe(host, port, Some(protocol), false);
        }
        self.probe_favorites();
    }
}

async fn register(
    private_key: &str,
    cert: &str,
    host: &str,
    port: u16,
    protocol: ProtocolType,
    dto: &RegisterDtoV2,
) -> Result<Device, String> {
    let client = LsHttpClientV2::try_new(private_key, cert, None, Some(PROBE_TIMEOUT))
        .map_err(|e| e.to_string())?;
    let response = client
        .register(protocol, host, port, dto.clone())
        .await
        .map_err(|e| format!("{host}:{port}: {}", crate::util::error::ErrorChain(&e)))?;
    // Under TLS the certificate is the identity, not the claimed fingerprint.
    let fingerprint = match protocol {
        ProtocolType::Https => response
            .cert_fingerprint
            .ok_or_else(|| "no peer certificate".to_string())?,
        ProtocolType::Http => response.body.fingerprint.clone(),
    };
    let body = response.body;
    Ok(Device {
        fingerprint,
        alias: body.alias,
        version: body.version,
        device_model: body.device_model,
        device_type: body.device_type,
        host: host.to_string(),
        port,
        protocol,
        favorite: false,
    })
}
