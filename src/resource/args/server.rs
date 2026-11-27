//! Arguments of server-wide actions: banned addresses.

/// Parses an IPv4 or IPv6 address argument; anything else is a Lua error.
pub(crate) fn ip_arg(ip: &str) -> mlua::Result<std::net::IpAddr> {
    ip.parse()
        .map_err(|_| mlua::Error::RuntimeError(format!("expected an IP address, got {ip:?}")))
}
