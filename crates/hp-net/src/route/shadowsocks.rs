//! `Shadowsocks`: the connection itself is encrypted, the address goes inside.

use std::io;

use hp_domain::host::Host;
use hp_domain::route::{Cipher, ProxyProblem};
use shadowsocks::ProxyClientStream;
use shadowsocks::config::{ServerConfig, ServerType};
use shadowsocks::context::{Context, SharedContext};
use shadowsocks::crypto::CipherKind;
use shadowsocks::net::UdpSocket;
use shadowsocks::relay::socks5::Address;
use shadowsocks::relay::udprelay::ProxySocket;
use shadowsocks::relay::udprelay::options::UdpSocketControlData;
use shadowsocks::relay::udprelay::proxy_socket::UdpSocketType;
use uuid::Uuid;

use crate::{Stream, Target};

/// Datagrams to and from the server, each encrypted on its own.
pub struct Sealed {
    socket: ProxySocket<UdpSocket>,
    /// The number of this association and of its last datagram. The ciphers of 2022 send
    /// both, and the server drops a datagram whose numbers it has already seen.
    control: UdpSocketControlData,
}

impl Sealed {
    pub async fn send(&mut self, target: &Target, data: &[u8]) -> io::Result<()> {
        self.control.packet_id += 1;
        let to = address(target);
        self.socket
            .send_with_ctrl(&to, &self.control, data)
            .await
            .map_err(io::Error::other)?;
        Ok(())
    }

    /// The next datagram meant for this association.
    pub async fn receive(&self, buffer: &mut [u8]) -> io::Result<(usize, Target)> {
        loop {
            let (length, from, _, control) = self
                .socket
                .recv_with_ctrl(buffer)
                .await
                .map_err(io::Error::other)?;
            let is_mine = control
                .is_none_or(|control| control.client_session_id == self.control.client_session_id);
            if let (true, Some(from)) = (is_mine, target(from)) {
                return Ok((length, from));
            }
        }
    }
}

pub struct Cryptor {
    context: SharedContext,
    server: ServerConfig,
}

impl Cryptor {
    pub fn new(cipher: Cipher, password: &str) -> Result<Self, ProxyProblem> {
        let kind = match cipher {
            Cipher::Aes128Gcm => CipherKind::AES_128_GCM,
            Cipher::Aes256Gcm => CipherKind::AES_256_GCM,
            Cipher::ChaCha20Poly1305 => CipherKind::CHACHA20_POLY1305,
            Cipher::Blake3Aes128Gcm => CipherKind::AEAD2022_BLAKE3_AES_128_GCM,
            Cipher::Blake3Aes256Gcm => CipherKind::AEAD2022_BLAKE3_AES_256_GCM,
            Cipher::Blake3ChaCha20Poly1305 => CipherKind::AEAD2022_BLAKE3_CHACHA20_POLY1305,
        };
        // The library asks for the address of the server but does not use it here: the
        // connection is already open.
        let server = ServerConfig::new(("server".to_owned(), 0), password, kind)
            .map_err(|_| ProxyProblem::Password)?;
        Ok(Self {
            context: Context::new_shared(ServerType::Local),
            server,
        })
    }

    /// The server never says whether it reached `next`: a failure is a closed connection.
    pub fn wrap(&self, stream: Stream, next: &Target) -> Stream {
        let context = SharedContext::clone(&self.context);
        Box::new(ProxyClientStream::from_stream(
            context,
            stream,
            &self.server,
            address(next),
        ))
    }

    /// `socket` must be connected to the server.
    pub fn datagrams(&self, socket: tokio::net::UdpSocket) -> Sealed {
        let context = SharedContext::clone(&self.context);
        let kind = UdpSocketType::Client;
        let mut control = UdpSocketControlData::default();
        control.client_session_id = Uuid::new_v4().as_u64_pair().1;
        Sealed {
            socket: ProxySocket::from_socket(kind, context, &self.server, socket.into()),
            control,
        }
    }
}

fn address(target: &Target) -> Address {
    match &target.host {
        Host::Ip(ip) => Address::SocketAddress((*ip, target.port).into()),
        Host::Name(name) => Address::DomainNameAddress(name.clone(), target.port),
    }
}

fn target(address: Address) -> Option<Target> {
    match address {
        Address::SocketAddress(address) => Some(address.into()),
        Address::DomainNameAddress(name, port) => Some(Target {
            host: name.parse().ok()?,
            port,
        }),
    }
}
