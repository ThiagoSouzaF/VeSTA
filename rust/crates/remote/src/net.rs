//! Onde o servidor pode escutar e de quem aceita pedidos. Nunca 0.0.0.0 e nunca rede local.

use std::net::{IpAddr, Ipv4Addr};

use vesta_contract::remote::RemoteBind;

/// 100.64.0.0/10, a faixa do Tailscale. Sozinha não prova Tailscale (WSL e Docker usam a mesma): o endereço de
/// escuta só vem do próprio programa do Tailscale.
pub fn is_tailscale_ip(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    a == 100 && (64..=127).contains(&b)
}

/// Só este computador ou a rede do Tailscale.
pub fn peer_allowed(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => v4.is_loopback() || is_tailscale_ip(v4),
        IpAddr::V6(v6) => v6.is_loopback(),
    }
}

/// Os endereços em que escutar; o primeiro é o do endereço de pareamento.
pub fn hosts(bind: RemoteBind, tailscale: Option<Ipv4Addr>) -> Result<Vec<Ipv4Addr>, &'static str> {
    match (bind, tailscale.filter(|ip| is_tailscale_ip(*ip))) {
        (RemoteBind::Localhost, _) => Ok(vec![Ipv4Addr::LOCALHOST]),
        // O loopback junto deixa o `tailscale serve` alcançar o VeSTA.
        (RemoteBind::Tailscale, Some(ip)) => Ok(vec![ip, Ipv4Addr::LOCALHOST]),
        (RemoteBind::Tailscale, None) => {
            Err("Tailscale não detectado neste computador. Instale e entre na sua \
                                              conta, ou escolha \"Somente este computador\".")
        }
    }
}

/// Contra DNS rebinding: só endereços literais, `localhost` e nomes do Tailscale (`*.ts.net`).
pub fn host_allowed(host: &str) -> bool {
    if host.is_empty() || host.len() > 255 {
        return false;
    }
    let name = match host.rsplit_once(':') {
        Some((name, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
    }
    .to_ascii_lowercase();
    if name == "localhost" || name.parse::<Ipv4Addr>().is_ok() {
        return true;
    }
    if let Some(v6) = name.strip_prefix('[').and_then(|n| n.strip_suffix(']')) {
        return v6.parse::<std::net::Ipv6Addr>().is_ok();
    }
    let label = |l: &str| !l.is_empty() && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    name.strip_suffix(".ts.net").is_some_and(|rest| rest.split('.').all(label))
}

/// Sem CORS: um `Origin` presente tem que ser o próprio endereço pedido.
pub fn origin_allowed(origin: Option<&str>, host: &str) -> bool {
    let Some(origin) = origin else { return true };
    let (rest, default) = if let Some(rest) = origin.strip_prefix("https://") {
        (rest, ":443")
    } else if let Some(rest) = origin.strip_prefix("http://") {
        (rest, ":80")
    } else {
        return false;
    };
    let plain = |a: &str| a.strip_suffix(default).unwrap_or(a).to_ascii_lowercase();
    plain(rest) == plain(host)
}

/// A chave dos limites. Só quando a conexão é local (o `tailscale serve`) vale o último `X-Forwarded-For`, que o
/// proxy acrescenta. Um processo local poderia forjá-lo, mas ele já tem o computador inteiro.
pub fn client_ip(peer: IpAddr, forwarded: Option<&str>) -> IpAddr {
    let peer = peer.to_canonical();
    let real = forwarded.and_then(|f| f.rsplit(',').find(|x| !x.trim().is_empty()));
    match real.and_then(|x| x.trim().parse::<IpAddr>().ok()) {
        Some(real) if peer.is_loopback() => real.to_canonical(),
        _ => peer,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_listens_only_on_loopback_and_tailscale() {
        let ts = Ipv4Addr::new(100, 90, 1, 2);
        assert_eq!(hosts(RemoteBind::Localhost, Some(ts)).unwrap(), [Ipv4Addr::LOCALHOST]);
        assert_eq!(hosts(RemoteBind::Tailscale, Some(ts)).unwrap(), [ts, Ipv4Addr::LOCALHOST]);
        for lan in [None, Some(Ipv4Addr::new(192, 168, 0, 5)), Some(Ipv4Addr::UNSPECIFIED)] {
            assert!(hosts(RemoteBind::Tailscale, lan).is_err());
        }
        assert!(peer_allowed(IpAddr::V4(ts)) && peer_allowed("127.0.0.1".parse().unwrap()));
        assert!(
            !peer_allowed("192.168.0.9".parse().unwrap()) && !peer_allowed("100.128.0.1".parse().unwrap())
        );
    }

    #[test]
    fn foreign_hosts_and_origins_are_refused() {
        for ok in ["localhost:47900", "127.0.0.1", "100.90.1.2:80", "[::1]:1", "pc.tail1.ts.net"] {
            assert!(host_allowed(ok), "{ok}");
        }
        for bad in
            ["", "evil.com", "ts.net", "a.ts.net.evil.com", "localhost.evil.com", "a..ts.net", "x@y.ts.net"]
        {
            assert!(!host_allowed(bad), "{bad}");
        }
        assert!(origin_allowed(None, "a:1") && origin_allowed(Some("http://a:1"), "a:1"));
        assert!(origin_allowed(Some("https://pc.t.ts.net"), "pc.t.ts.net:443"));
        for bad in ["http://evil.com", "null", "http://a:2", "file://a:1", "http://a:1/x"] {
            assert!(!origin_allowed(Some(bad), "a:1"), "{bad}");
        }
    }

    #[test]
    fn forwarded_addresses_count_only_through_the_local_proxy() {
        let local: IpAddr = "127.0.0.1".parse().unwrap();
        let remote: IpAddr = "100.90.0.1".parse().unwrap();
        assert_eq!(client_ip(local, Some("1.1.1.1, 100.70.0.9")).to_string(), "100.70.0.9");
        assert_eq!(client_ip(local, Some("lixo")), local);
        assert_eq!(client_ip(remote, Some("1.2.3.4")), remote);
    }
}
