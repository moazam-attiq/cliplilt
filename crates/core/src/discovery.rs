//! Finding ClipLilt computers on the same network by name, with mDNS.
//!
//! Anyone on the network can announce anything, so what is found here is only a
//! hint about where to connect. Trust comes from pairing.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};

use crate::Computer;

/// mDNS allows 255 bytes for a property and its name.
const MAX_NAME_BYTES: usize = 200;

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub id: String,
    pub name: String,
    /// IP address, without a port.
    pub address: String,
    /// Where it accepts paired computers.
    pub port: u16,
}

fn short_id(id: &str) -> &str {
    &id[..id.len().min(16)]
}

/// The `.local` name `Discovery` announces for a computer. It always leads to the
/// current IP address.
pub fn local_name(id: &str) -> String {
    format!("cliplilt-{}.local", short_id(id))
}

/// Announces this computer and collects others for as long as it is kept.
pub struct Discovery {
    daemon: ServiceDaemon,
    found: Arc<Mutex<HashMap<String, Found>>>,
}

impl Discovery {
    /// `service` is a type such as `_cliplilt._tcp.local.`.
    pub fn start(computer: &Computer, service: &str, port: u16) -> Result<Self, mdns_sd::Error> {
        let (id, name) = (&computer.identity.id, &computer.identity.name);
        let name = &name[..name.floor_char_boundary(MAX_NAME_BYTES)];
        let info = ServiceInfo::new(
            service,
            short_id(id),
            &format!("{}.", local_name(id)),
            "",
            port,
            &[("id", id.as_str()), ("name", name)][..],
        )?
        .enable_addr_auto();

        let daemon = ServiceDaemon::new()?;
        daemon.register(info)?;
        let events = daemon.browse(service)?;
        let found = Arc::<Mutex<HashMap<String, Found>>>::default();
        let (seen, own_id) = (found.clone(), id.clone());
        // Ends when the daemon shuts down.
        std::thread::spawn(move || {
            while let Ok(event) = events.recv() {
                let mut seen = seen.lock().unwrap_or_else(PoisonError::into_inner);
                match event {
                    ServiceEvent::ServiceResolved(service) => {
                        let text = |key| service.get_property_val_str(key).map(String::from);
                        let address = service.get_addresses_v4().into_iter().min();
                        if let (Some(id), Some(name), Some(address)) =
                            (text("id"), text("name"), address)
                            && id != own_id
                        {
                            let found = Found {
                                id,
                                name,
                                address: address.to_string(),
                                port: service.port,
                            };
                            seen.insert(service.fullname, found);
                        }
                    }
                    ServiceEvent::ServiceRemoved(_, fullname) => {
                        seen.remove(&fullname);
                    }
                    _ => {}
                }
            }
        });
        Ok(Self { daemon, found })
    }

    /// Other computers seen right now, by name.
    pub fn found(&self) -> Vec<Found> {
        let found = self.found.lock().unwrap_or_else(PoisonError::into_inner);
        let mut found: Vec<_> = found.values().cloned().collect();
        found.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
        found
    }
}

impl Drop for Discovery {
    fn drop(&mut self) {
        let _ = self.daemon.shutdown();
    }
}
