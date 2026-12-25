//! MLLP Connection Pooling
//!
//! This module provides connection pooling for MLLP clients, enabling efficient
//! reuse of connections when sending multiple messages to the same server.
//!
//! # Overview
//!
//! Connection pooling reduces the overhead of establishing new TCP connections
//! for each message exchange. This is particularly important in high-throughput
//! scenarios where latency matters.
//!
//! # Examples
//!
//! ```no_run
//! use vyna_hl7_mllp::{MllpPool, PoolConfig};
//! use vyna_hl7_core::message::Message;
//!
//! # async fn example() -> vyna_hl7_core::error::Result<()> {
//! // Create a pool with default settings
//! let pool = MllpPool::new("localhost:2575").await?;
//!
//! // Create a pool with custom configuration
//! let pool = MllpPool::with_config(
//!     "localhost:2575",
//!     PoolConfig::new()
//!         .with_max_connections(10)
//!         .with_min_connections(2)
//! ).await?;
//!
//! // Send a message using a pooled connection
//! let message = Message::new();
//! let ack = pool.send(&message).await?;
//!
//! // The connection is automatically returned to the pool
//! # Ok(())
//! # }
//! ```

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, OwnedSemaphorePermit, Semaphore};

use vyna_hl7_core::error::{Error, Result};
use vyna_hl7_core::message::Message;

use crate::{MllpClient, MllpConfig};

#[cfg(feature = "tls")]
use crate::tls::TlsClientConfig;

/// Configuration for the connection pool
///
/// Checked-out connections are validated by the time-based
/// `idle_timeout`/`max_lifetime` bounds only; the pool performs no I/O
/// health probe on checkout.
#[derive(Debug, Clone)]
pub struct PoolConfig {
    /// Maximum number of connections in the pool (default: 10)
    pub max_connections: usize,
    /// Minimum number of connections to maintain (default: 1).
    /// Clamped to `max_connections` when the pool is built.
    pub min_connections: usize,
    /// Maximum time to wait for a connection (default: 30 seconds)
    pub acquire_timeout: Duration,
    /// Maximum idle time before a connection is closed (default: 5 minutes)
    pub idle_timeout: Duration,
    /// Maximum lifetime of a connection (default: 30 minutes)
    pub max_lifetime: Duration,
    /// How often to check for idle connections (default: 60 seconds).
    ///
    /// There is no background reaper; call [`MllpPool::cleanup`] on this
    /// schedule to evict idle and expired connections.
    pub cleanup_interval: Duration,
    /// MLLP configuration for connections
    pub mllp_config: MllpConfig,
}

impl Default for PoolConfig {
    fn default() -> Self {
        Self {
            max_connections: 10,
            min_connections: 1,
            acquire_timeout: Duration::from_secs(30),
            idle_timeout: Duration::from_secs(300), // 5 minutes
            max_lifetime: Duration::from_secs(1800), // 30 minutes
            cleanup_interval: Duration::from_secs(60),
            mllp_config: MllpConfig::default(),
        }
    }
}

impl PoolConfig {
    /// Create a new pool configuration with defaults
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the maximum number of connections
    pub fn with_max_connections(mut self, max: usize) -> Self {
        self.max_connections = max;
        self
    }

    /// Set the minimum number of connections
    pub fn with_min_connections(mut self, min: usize) -> Self {
        self.min_connections = min;
        self
    }

    /// Set the acquire timeout
    pub fn with_acquire_timeout(mut self, timeout: Duration) -> Self {
        self.acquire_timeout = timeout;
        self
    }

    /// Set the idle timeout
    pub fn with_idle_timeout(mut self, timeout: Duration) -> Self {
        self.idle_timeout = timeout;
        self
    }

    /// Set the maximum connection lifetime
    pub fn with_max_lifetime(mut self, lifetime: Duration) -> Self {
        self.max_lifetime = lifetime;
        self
    }

    /// Set how often idle connections should be cleaned up
    pub fn with_cleanup_interval(mut self, interval: Duration) -> Self {
        self.cleanup_interval = interval;
        self
    }

    /// Set the MLLP configuration
    pub fn with_mllp_config(mut self, config: MllpConfig) -> Self {
        self.mllp_config = config;
        self
    }
}

/// Wrapper for a pooled connection with metadata
struct PooledConnection {
    client: MllpClient,
    created_at: Instant,
    last_used: Instant,
}

impl PooledConnection {
    fn new(client: MllpClient) -> Self {
        let now = Instant::now();
        Self {
            client,
            created_at: now,
            last_used: now,
        }
    }

    fn is_expired(&self, config: &PoolConfig) -> bool {
        self.created_at.elapsed() > config.max_lifetime
    }

    fn is_idle(&self, config: &PoolConfig) -> bool {
        self.last_used.elapsed() > config.idle_timeout
    }

    fn touch(&mut self) {
        self.last_used = Instant::now();
    }
}

/// A connection in use and its place in the pool.
///
/// Dropping it gives the place back and closes the connection: a send that
/// was cancelled must not leave its reply to the next message.
struct Checkout<'a> {
    pool: &'a MllpPool,
    conn: Option<PooledConnection>,
    // After `conn`: the place is free once the connection is gone.
    _permit: OwnedSemaphorePermit,
}

impl<'a> Checkout<'a> {
    fn new(pool: &'a MllpPool, mut conn: PooledConnection, permit: OwnedSemaphorePermit) -> Self {
        conn.touch();
        pool.active_count.fetch_add(1, Ordering::SeqCst);
        Self {
            pool,
            conn: Some(conn),
            _permit: permit,
        }
    }

    /// Close the connection and give the place back.
    async fn close(mut self) {
        if let Some(conn) = self.conn.take() {
            self.pool.lock_stats().connections_closed += 1;
            drop(conn.client.close().await);
        }
    }
}

impl Drop for Checkout<'_> {
    fn drop(&mut self) {
        self.pool.active_count.fetch_sub(1, Ordering::SeqCst);
        let mut stats = self.pool.lock_stats();
        stats.active_connections = stats.active_connections.saturating_sub(1);
        if self.conn.is_some() {
            stats.connections_closed += 1;
        }
    }
}

/// Statistics for the connection pool
#[derive(Debug, Clone, Default)]
pub struct PoolStats {
    /// Total connections created
    pub connections_created: usize,
    /// Total connections closed
    pub connections_closed: usize,
    /// Current number of idle connections
    pub idle_connections: usize,
    /// Current number of active (in-use) connections
    pub active_connections: usize,
    /// Number of times a connection was acquired from the pool
    pub acquires: usize,
    /// Number of times a connection request had to wait
    pub waits: usize,
    /// Number of times a connection was recycled (returned to pool)
    pub recycles: usize,
    /// Number of acquire timeouts
    pub timeouts: usize,
}

/// Connection pool for MLLP clients
///
/// Manages a pool of connections to a single MLLP server endpoint.
pub struct MllpPool {
    address: String,
    config: PoolConfig,
    connections: Arc<Mutex<VecDeque<PooledConnection>>>,
    semaphore: Arc<Semaphore>,
    stats: Arc<std::sync::Mutex<PoolStats>>,
    active_count: Arc<AtomicUsize>,
    #[cfg(feature = "tls")]
    tls_config: Option<TlsClientConfig>,
    #[cfg(feature = "tls")]
    server_name: Option<String>,
}

impl MllpPool {
    /// Create a new connection pool with default configuration
    pub async fn new(address: &str) -> Result<Self> {
        Self::with_config(address, PoolConfig::default()).await
    }

    /// Create a new connection pool with custom configuration
    ///
    /// A `min_connections` above `max_connections` is clamped to the max
    /// (rather than rejected): the builder sets the two bounds
    /// independently, and treating min as "up to max" keeps every builder
    /// order usable while honoring the `max_connections` cap.
    pub async fn with_config(address: &str, mut config: PoolConfig) -> Result<Self> {
        config.min_connections = config.min_connections.min(config.max_connections);
        let pool = Self {
            address: address.to_string(),
            connections: Arc::new(Mutex::new(VecDeque::with_capacity(config.max_connections))),
            semaphore: Arc::new(Semaphore::new(config.max_connections)),
            stats: Arc::new(std::sync::Mutex::new(PoolStats::default())),
            active_count: Arc::new(AtomicUsize::new(0)),
            #[cfg(feature = "tls")]
            tls_config: None,
            #[cfg(feature = "tls")]
            server_name: None,
            config,
        };

        // Pre-create minimum connections
        pool.initialize_connections().await?;

        Ok(pool)
    }

    /// Create a new TLS connection pool
    #[cfg(feature = "tls")]
    pub async fn new_tls(
        address: &str,
        server_name: &str,
        tls_config: TlsClientConfig,
    ) -> Result<Self> {
        Self::with_tls_config(address, server_name, tls_config, PoolConfig::default()).await
    }

    /// Create a new TLS connection pool with custom configuration
    ///
    /// Like [`MllpPool::with_config`], a `min_connections` above
    /// `max_connections` is clamped to the max.
    #[cfg(feature = "tls")]
    pub async fn with_tls_config(
        address: &str,
        server_name: &str,
        tls_config: TlsClientConfig,
        mut config: PoolConfig,
    ) -> Result<Self> {
        config.min_connections = config.min_connections.min(config.max_connections);
        let pool = Self {
            address: address.to_string(),
            connections: Arc::new(Mutex::new(VecDeque::with_capacity(config.max_connections))),
            semaphore: Arc::new(Semaphore::new(config.max_connections)),
            stats: Arc::new(std::sync::Mutex::new(PoolStats::default())),
            active_count: Arc::new(AtomicUsize::new(0)),
            tls_config: Some(tls_config),
            server_name: Some(server_name.to_string()),
            config,
        };

        pool.initialize_connections().await?;

        Ok(pool)
    }

    /// Initialize minimum connections
    async fn initialize_connections(&self) -> Result<()> {
        for _ in 0..self.config.min_connections {
            let client = self.create_connection().await?;
            let conn = PooledConnection::new(client);

            let mut connections = self.connections.lock().await;
            connections.push_back(conn);

            let mut stats = self.lock_stats();
            stats.connections_created += 1;
            stats.idle_connections += 1;
        }
        Ok(())
    }

    /// Create a new connection
    async fn create_connection(&self) -> Result<MllpClient> {
        #[cfg(feature = "tls")]
        if let (Some(tls_config), Some(server_name)) = (&self.tls_config, &self.server_name) {
            return MllpClient::connect_tls_with_config(
                &self.address,
                server_name,
                tls_config.clone(),
                self.config.mllp_config.clone(),
            )
            .await;
        }

        MllpClient::connect_with_config(&self.address, self.config.mllp_config.clone()).await
    }

    /// Acquire a connection from the pool
    async fn acquire(&self) -> Result<Checkout<'_>> {
        // Fast path: a permit available immediately means no waiting.
        let permit = match self.semaphore.clone().try_acquire_owned() {
            Ok(permit) => permit,
            Err(tokio::sync::TryAcquireError::Closed) => {
                return Err(Error::Network("Semaphore closed".to_string()));
            }
            Err(_) => {
                // All permits are checked out: this request really waits.
                {
                    let mut stats = self.lock_stats();
                    stats.waits += 1;
                }
                tokio::time::timeout(
                    self.config.acquire_timeout,
                    self.semaphore.clone().acquire_owned(),
                )
                .await
                .map_err(|_| {
                    self.lock_stats().timeouts += 1;
                    Error::Network(format!(
                        "Connection pool acquire timeout after {:?}",
                        self.config.acquire_timeout
                    ))
                })?
                .map_err(|e| Error::Network(format!("Semaphore closed: {}", e)))?
            }
        };

        // Try to get an existing connection
        loop {
            let idle = self.connections.lock().await.pop_front();
            let Some(mut conn) = idle else {
                // No idle connections, create a new one
                let client = self.create_connection().await?;
                let checkout = Checkout::new(self, PooledConnection::new(client), permit);
                let mut stats = self.lock_stats();
                stats.connections_created += 1;
                stats.acquires += 1;
                stats.active_connections += 1;
                drop(stats);
                return Ok(checkout);
            };

            // Check if connection is still valid. Servers close connections
            // that are idle for long, and a send on one of those is lost.
            if conn.is_expired(&self.config)
                || conn.is_idle(&self.config)
                || !conn.client.is_reusable()
            {
                // Connection expired, close it and try again
                {
                    let mut stats = self.lock_stats();
                    stats.connections_closed += 1;
                    stats.idle_connections = stats.idle_connections.saturating_sub(1);
                }
                drop(conn.client.close().await);
                continue;
            }

            // Good connection found
            let checkout = Checkout::new(self, conn, permit);
            let mut stats = self.lock_stats();
            stats.acquires += 1;
            stats.idle_connections = stats.idle_connections.saturating_sub(1);
            stats.active_connections += 1;
            drop(stats);
            return Ok(checkout);
        }
    }

    /// Return a connection to the pool
    async fn release(&self, mut checkout: Checkout<'_>) {
        // Check if we should keep this connection
        if checkout
            .conn
            .as_ref()
            .is_some_and(|conn| conn.is_expired(&self.config))
        {
            checkout.close().await;
            return;
        }

        let mut connections = self.connections.lock().await;
        if let Some(mut conn) = checkout.conn.take() {
            conn.touch();
            connections.push_back(conn);
            let mut stats = self.lock_stats();
            stats.recycles += 1;
            stats.idle_connections += 1;
        }
        // Dropping the checkout frees the place, now that the connection
        // is there for whoever takes it.
    }

    /// Send a message using a pooled connection
    ///
    /// This method acquires a connection from the pool, sends the message,
    /// and returns the connection to the pool. When the send fails, or the
    /// returned future is dropped before it completes, the connection is
    /// closed instead.
    pub async fn send(&self, message: &Message) -> Result<Message> {
        let mut checkout = self.acquire().await?;
        let conn = checkout
            .conn
            .as_mut()
            .ok_or_else(|| Error::Network("Connection pool gave no connection".to_string()))?;

        match conn.client.send_message(message).await {
            Ok(ack) => {
                // Success - return connection to pool
                self.release(checkout).await;
                Ok(ack)
            }
            Err(e) => {
                // Error - close the connection and don't return to pool
                checkout.close().await;
                Err(e)
            }
        }
    }

    /// The counters. The lock is never held across an await.
    fn lock_stats(&self) -> std::sync::MutexGuard<'_, PoolStats> {
        self.stats.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Get current pool statistics
    pub async fn stats(&self) -> PoolStats {
        self.lock_stats().clone()
    }

    /// Get the number of currently active (in-use) connections
    pub fn active_connections(&self) -> usize {
        self.active_count.load(Ordering::SeqCst)
    }

    /// Get the number of idle connections
    pub async fn idle_connections(&self) -> usize {
        self.connections.lock().await.len()
    }

    /// Close all connections and clear the pool
    pub async fn close(&self) {
        let mut connections = self.connections.lock().await;

        while let Some(conn) = connections.pop_front() {
            drop(conn.client.close().await);
        }

        let mut stats = self.lock_stats();
        stats.connections_closed += stats.idle_connections;
        stats.idle_connections = 0;
    }

    /// Remove idle and expired connections
    pub async fn cleanup(&self) {
        let mut connections = self.connections.lock().await;

        // NOTE: idle connections hold no semaphore permits (a permit is
        // only held by a `Checkout`), so evicting them must NOT add permits back.
        let mut kept = VecDeque::with_capacity(connections.len());
        let mut removed = 0;
        while let Some(conn) = connections.pop_front() {
            if conn.is_expired(&self.config) || conn.is_idle(&self.config) {
                // Gracefully close evicted connections (orderly shutdown,
                // e.g. TLS close_notify) rather than just dropping them.
                drop(conn.client.close().await);
                removed += 1;
            } else {
                kept.push_back(conn);
            }
        }
        *connections = kept;
        let mut stats = self.lock_stats();
        stats.connections_closed += removed;
        stats.idle_connections = connections.len();
    }

    /// Ensure minimum connections are maintained
    ///
    /// Checked-out connections count toward the minimum, and the total
    /// never grows past `max_connections`.
    pub async fn maintain_min_connections(&self) -> Result<()> {
        let connections = self.connections.lock().await;
        let current_count = connections.len() + self.active_count.load(Ordering::SeqCst);
        let target = self.config.min_connections.min(self.config.max_connections);

        if current_count < target {
            let needed = target - current_count;
            drop(connections);

            for _ in 0..needed {
                match self.create_connection().await {
                    Ok(client) => {
                        let conn = PooledConnection::new(client);
                        let mut connections = self.connections.lock().await;
                        // Others may have connected in the meantime.
                        let active = self.active_count.load(Ordering::SeqCst);
                        if connections.len() + active >= target {
                            break;
                        }
                        connections.push_back(conn);

                        let mut stats = self.lock_stats();
                        stats.connections_created += 1;
                        stats.idle_connections += 1;
                    }
                    Err(_e) => {
                        // Best-effort: creation failures are dropped so one
                        // bad dial doesn't fail the entire maintenance pass.
                    }
                }
            }
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A server that closes an idle connection must not cost a message.
    #[tokio::test]
    async fn a_connection_the_server_closed_is_not_used_again() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let (closed, mut was_closed) = tokio::sync::mpsc::channel(4);
        tokio::spawn(async move {
            // One exchange per connection.
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 4096];
                assert!(socket.read(&mut buf).await.unwrap() > 0);
                let ack = b"\x0bMSH|^~\\&|||||20240101||ACK|1|P|2.5\rMSA|AA|1\r\x1c\r";
                socket.write_all(ack).await.unwrap();
                drop(socket);
                closed.send(()).await.unwrap();
            }
        });
        let config = PoolConfig::new().with_min_connections(0);
        let pool = MllpPool::with_config(&addr, config).await.unwrap();
        let message =
            vyna_hl7_parser::parse_message("MSH|^~\\&|A|B|C|D|20240101||ADT^A01|1|P|2.5\r")
                .unwrap();
        for _ in 0..3 {
            pool.send(&message).await.expect("sent on a new connection");
            was_closed.recv().await.unwrap();
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let stats = pool.stats().await;
        assert_eq!((stats.connections_created, stats.idle_connections), (3, 1));
    }
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    /// Spawn a minimal MLLP server that ACKs every framed message it receives.
    async fn spawn_ack_server() -> (String, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let handle = tokio::spawn(async move {
            loop {
                let (mut socket, _) = match listener.accept().await {
                    Ok(s) => s,
                    Err(_) => break,
                };
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 4096];
                    loop {
                        match socket.read(&mut tmp).await {
                            Ok(0) => break,
                            Ok(n) => {
                                buf.extend_from_slice(&tmp[..n]);
                                while let Some(end) = find_frame_end(&buf) {
                                    let ack = concat!(
                                        "\x0BMSH|^~\\&|SRV|F|SND|F|20240101||ACK^A01|1|P|2.5\r",
                                        "MSA|AA|1\r\x1C\x0D",
                                    );
                                    if socket.write_all(ack.as_bytes()).await.is_err() {
                                        break;
                                    }
                                    buf.drain(..end);
                                }
                            }
                            Err(_) => break,
                        }
                    }
                });
            }
        });
        (addr, handle)
    }

    fn find_frame_end(buf: &[u8]) -> Option<usize> {
        buf.windows(2)
            .position(|w| w[0] == 0x1C && w[1] == 0x0D)
            .map(|pos| pos + 2)
    }

    fn test_message() -> Message {
        vyna_hl7_parser::parse_message(
            "MSH|^~\\&|SND|F|SRV|F|20240101||ADT^A01|1|P|2.5\rPID|1||123^^^F^MR\r",
        )
        .unwrap()
    }

    /// Guard for finding 1 (permit half): the pool must stay usable
    /// across cleanup()/close() cycles. Idle connections hold no permits,
    /// so evicting them returns none; if that invariant ever breaks, later
    /// sends would hit the acquire timeout.
    #[tokio::test]
    async fn test_pool_usable_after_cleanup_and_close() {
        let (addr, _server) = spawn_ack_server().await;
        let pool = MllpPool::with_config(
            &addr,
            PoolConfig::new()
                .with_min_connections(0)
                .with_max_connections(2)
                .with_acquire_timeout(Duration::from_secs(5)),
        )
        .await
        .unwrap();

        pool.send(&test_message()).await.unwrap();
        pool.cleanup().await;
        pool.send(&test_message()).await.unwrap();
        pool.close().await;
        pool.send(&test_message()).await.unwrap();

        let stats = pool.stats().await;
        assert_eq!(stats.acquires, 3);
        assert_eq!(stats.timeouts, 0);
    }

    /// Finding 1 (close half): cleanup() must gracefully close evicted
    /// connections. The server observes EOF and the stats account for it.
    #[tokio::test]
    async fn test_cleanup_closes_evicted_connections() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let accept = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            socket
        });

        let pool = MllpPool::with_config(
            &addr,
            PoolConfig::new()
                .with_min_connections(1)
                .with_idle_timeout(Duration::from_millis(50)),
        )
        .await
        .unwrap();

        let mut server_side = accept.await.unwrap();
        // Let the pooled connection go idle, then reap it.
        tokio::time::sleep(Duration::from_millis(100)).await;
        pool.cleanup().await;

        let stats = pool.stats().await;
        assert_eq!(stats.idle_connections, 0);
        assert_eq!(stats.connections_closed, 1);
        assert_eq!(pool.idle_connections().await, 0);

        // The evicted connection was closed: the server reads EOF.
        let mut buf = [0u8; 16];
        let read = tokio::time::timeout(Duration::from_secs(5), server_side.read(&mut buf)).await;
        assert!(
            matches!(read, Ok(Ok(0))),
            "evicted connection was not closed: {read:?}"
        );
    }

    #[test]
    fn test_pool_config_builder() {
        let config = PoolConfig::new()
            .with_max_connections(20)
            .with_min_connections(5)
            .with_acquire_timeout(Duration::from_secs(60))
            .with_idle_timeout(Duration::from_secs(120))
            .with_max_lifetime(Duration::from_secs(600))
            .with_cleanup_interval(Duration::from_secs(30));

        assert_eq!(config.max_connections, 20);
        assert_eq!(config.min_connections, 5);
        assert_eq!(config.acquire_timeout, Duration::from_secs(60));
        assert_eq!(config.idle_timeout, Duration::from_secs(120));
        assert_eq!(config.max_lifetime, Duration::from_secs(600));
        assert_eq!(config.cleanup_interval, Duration::from_secs(30));
    }

    #[test]
    fn test_pool_config_defaults() {
        let config = PoolConfig::default();

        assert_eq!(config.max_connections, 10);
        assert_eq!(config.min_connections, 1);
        assert_eq!(config.acquire_timeout, Duration::from_secs(30));
        assert_eq!(config.idle_timeout, Duration::from_secs(300));
    }

    #[test]
    fn test_pool_stats_default() {
        let stats = PoolStats::default();

        assert_eq!(stats.connections_created, 0);
        assert_eq!(stats.connections_closed, 0);
        assert_eq!(stats.idle_connections, 0);
        assert_eq!(stats.active_connections, 0);
    }

    #[tokio::test]
    async fn test_pooled_connection_expiry() {
        let config = PoolConfig::new()
            .with_idle_timeout(Duration::from_millis(50))
            .with_max_lifetime(Duration::from_millis(100));

        // Create a mock connection - in real tests we'd use the testing module
        // For now, just test the metadata
        let created_at = Instant::now() - Duration::from_millis(150);
        let last_used = Instant::now() - Duration::from_millis(75);

        let conn_metadata = (created_at, last_used);

        // Check expiry logic
        assert!(conn_metadata.0.elapsed() > config.max_lifetime); // expired by lifetime
        assert!(conn_metadata.1.elapsed() > config.idle_timeout); // expired by idle
    }

    /// `waits` counts requests that actually blocked for a permit: one
    /// uncontended send must leave it at 0.
    #[tokio::test]
    async fn test_uncontended_send_does_not_count_wait() {
        let (addr, _server) = spawn_ack_server().await;
        for min in [0, 1] {
            let pool = MllpPool::with_config(
                &addr,
                PoolConfig::new()
                    .with_min_connections(min)
                    .with_max_connections(5),
            )
            .await
            .unwrap();
            pool.send(&test_message()).await.unwrap();
            let stats = pool.stats().await;
            assert_eq!(stats.acquires, 1);
            assert_eq!(
                stats.waits, 0,
                "uncontended send counted a wait (min={min})"
            );
            pool.close().await;
        }
    }

    /// Spawn an ACK server that delays each ACK by `delay`, so two
    /// concurrent sends are guaranteed to overlap.
    async fn spawn_slow_ack_server(delay: Duration) -> (String, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let handle = tokio::spawn(async move {
            loop {
                let (mut socket, _) = match listener.accept().await {
                    Ok(s) => s,
                    Err(_) => break,
                };
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 4096];
                    loop {
                        match socket.read(&mut tmp).await {
                            Ok(0) => break,
                            Ok(n) => {
                                buf.extend_from_slice(&tmp[..n]);
                                while let Some(end) = find_frame_end(&buf) {
                                    tokio::time::sleep(delay).await;
                                    let ack = concat!(
                                        "\x0BMSH|^~\\&|SRV|F|SND|F|20240101||ACK^A01|1|P|2.5\r",
                                        "MSA|AA|1\r\x1C\x0D",
                                    );
                                    if socket.write_all(ack.as_bytes()).await.is_err() {
                                        break;
                                    }
                                    buf.drain(..end);
                                }
                            }
                            Err(_) => break,
                        }
                    }
                });
            }
        });
        (addr, handle)
    }

    /// `maintain_min_connections` must count checked-out connections:
    /// with max=2/min=2 and one connection held, topping up the idle
    /// count alone would leave 3 live TCP connections past the max.
    #[tokio::test]
    async fn test_maintain_min_connections_counts_active() {
        let (addr, _server) = spawn_ack_server().await;
        let pool = MllpPool::with_config(
            &addr,
            PoolConfig::new()
                .with_min_connections(2)
                .with_max_connections(2),
        )
        .await
        .unwrap();

        let held = pool.acquire().await.unwrap();
        assert_eq!(pool.active_connections(), 1);
        pool.maintain_min_connections().await.unwrap();

        let total = pool.idle_connections().await + pool.active_connections();
        assert!(
            total <= 2,
            "maintain opened past max_connections: idle={} active={}",
            pool.idle_connections().await,
            pool.active_connections()
        );
        pool.release(held).await;
    }

    /// A min above max is clamped to max at construction, so the pool
    /// never starts (or maintains) more idle connections than allowed.
    #[tokio::test]
    async fn test_pool_clamps_min_above_max() {
        let (addr, _server) = spawn_ack_server().await;
        let pool = MllpPool::with_config(
            &addr,
            PoolConfig::new()
                .with_min_connections(3)
                .with_max_connections(1),
        )
        .await
        .unwrap();

        assert_eq!(pool.idle_connections().await, 1);
        pool.maintain_min_connections().await.unwrap();
        assert_eq!(pool.idle_connections().await, 1);
        pool.close().await;
    }

    /// With a single permit and overlapping sends, the loser must count a
    /// wait while both sends still succeed.
    #[tokio::test]
    async fn test_contended_acquire_counts_wait() {
        let (addr, _server) = spawn_slow_ack_server(Duration::from_millis(300)).await;
        let pool = MllpPool::with_config(
            &addr,
            PoolConfig::new()
                .with_min_connections(0)
                .with_max_connections(1)
                .with_acquire_timeout(Duration::from_secs(10)),
        )
        .await
        .unwrap();

        let first_msg = test_message();
        let second_msg = test_message();
        let (first, second) = tokio::join!(pool.send(&first_msg), pool.send(&second_msg));
        first.unwrap();
        second.unwrap();

        let stats = pool.stats().await;
        assert_eq!(stats.acquires, 2);
        assert_eq!(stats.waits, 1);
        assert_eq!(stats.timeouts, 0);
        pool.close().await;
    }

    /// The first connection is accepted and never answered; every later
    /// one is acknowledged.
    async fn spawn_server_with_silent_first_connection() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        tokio::spawn(async move {
            let (_silent, _) = listener.accept().await.unwrap();
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut buf = [0u8; 4096];
                while matches!(socket.read(&mut buf).await, Ok(n) if n > 0) {
                    let ack =
                        "\x0BMSH|^~\\&|SRV|F|SND|F|20240101||ACK^A01|1|P|2.5\rMSA|AA|1\r\x1C\x0D";
                    socket.write_all(ack.as_bytes()).await.unwrap();
                }
            }
        });
        addr
    }

    #[tokio::test]
    async fn a_cancelled_send_gives_its_place_back() {
        let addr = spawn_server_with_silent_first_connection().await;
        let config = PoolConfig::new()
            .with_max_connections(1)
            .with_min_connections(0)
            .with_acquire_timeout(Duration::from_secs(2));
        let pool = MllpPool::with_config(&addr, config).await.unwrap();
        let message = test_message();

        let cancelled = tokio::time::timeout(Duration::from_millis(200), pool.send(&message)).await;
        assert!(cancelled.is_err(), "the first connection never answers");
        assert_eq!(pool.active_connections(), 0);
        let stats = pool.stats().await;
        assert_eq!(stats.active_connections, 0);
        assert_eq!(stats.connections_closed, 1);

        // The only place in the pool is free again, and the connection
        // with the unanswered message is not reused.
        pool.send(&message).await.unwrap();
        assert_eq!(pool.stats().await.connections_created, 2);
    }
}
