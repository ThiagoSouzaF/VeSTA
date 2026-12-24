//! O orçamento de conexões. Uma conexão é "pré-autenticação" até provar um token: cada IP tem poucas, todas juntas
//! são só uma parte do total (os aparelhos pareados sempre cabem). Atrás do `tailscale serve` tudo chega pelo
//! loopback, por isso o limite por IP não vale lá; o teto de pré-autenticação vale.

use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
};

const PER_IP: usize = 8;
const PRE_AUTH: usize = 120;
const TOTAL: usize = 200;

#[derive(Default)]
struct Counts {
    total: usize,
    pre_auth: usize,
    by_ip: HashMap<IpAddr, usize>,
}

#[derive(Clone, Default)]
pub struct Gate(Arc<Mutex<Counts>>);

/// A vaga de uma conexão; volta quando ela é solta.
pub struct Slot {
    gate: Gate,
    ip: IpAddr,
    authed: AtomicBool,
}

impl Gate {
    fn counts(&self) -> MutexGuard<'_, Counts> {
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn accept(&self, ip: IpAddr) -> Option<Slot> {
        let mut counts = self.counts();
        let mine = counts.by_ip.get(&ip).copied().unwrap_or(0);
        if counts.total >= TOTAL || counts.pre_auth >= PRE_AUTH || (!ip.is_loopback() && mine >= PER_IP) {
            return None;
        }
        counts.total += 1;
        counts.pre_auth += 1;
        counts.by_ip.insert(ip, mine + 1);
        Some(Slot { gate: self.clone(), ip, authed: AtomicBool::new(false) })
    }
}

impl Counts {
    fn leave_pre_auth(&mut self, ip: IpAddr) {
        self.pre_auth -= 1;
        match self.by_ip.get_mut(&ip) {
            Some(n) if *n > 1 => *n -= 1,
            _ => {
                self.by_ip.remove(&ip);
            }
        }
    }
}

impl Slot {
    pub fn is_authed(&self) -> bool {
        self.authed.load(Ordering::SeqCst)
    }

    pub fn authed(&self) {
        if !self.authed.swap(true, Ordering::SeqCst) {
            self.gate.counts().leave_pre_auth(self.ip);
        }
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut counts = self.gate.counts();
        counts.total -= 1;
        if !self.is_authed() {
            counts.leave_pre_auth(self.ip);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_address_cannot_starve_the_others_and_devices_keep_room() {
        let gate = Gate::default();
        let ip = |n: u8| IpAddr::from([100, 64, 0, n]);
        let mine: Vec<Slot> = (0..PER_IP).map(|_| gate.accept(ip(1)).unwrap()).collect();
        assert!(gate.accept(ip(1)).is_none(), "teto por IP");
        mine[0].authed();
        assert!(gate.accept(ip(1)).is_some(), "autenticada não conta");

        let local = IpAddr::from([127, 0, 0, 1]);
        let mut flood = Vec::new();
        while let Some(slot) = gate.accept(local) {
            flood.push(slot);
        }
        assert_eq!(flood.len(), PRE_AUTH - (PER_IP - 1), "teto de pré-autenticação");
        flood.iter().for_each(Slot::authed);
        assert!(gate.accept(local).is_some(), "ainda há lugar no total");
        drop((mine, flood));
        assert_eq!(gate.counts().total, 0);
        assert_eq!(gate.counts().pre_auth, 0);
    }
}
