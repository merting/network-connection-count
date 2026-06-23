use std::{
    io::ErrorKind,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use clap::Parser;
use tokio::{
    io::{AsyncWrite, AsyncWriteExt},
    net::TcpStream,
    time::{sleep, timeout},
};
use tokio_native_tls::{TlsConnector, native_tls};
use url::Url;

#[derive(Debug, Parser)]
#[command(
    name = "lianjieshu",
    about = "HTTP/HTTPS concurrent connection duration tester with throttled request sending"
)]
struct Args {
    #[arg(
        short,
        long,
        help = "Target URL, for example http://127.0.0.1:8080/test"
    )]
    url: String,

    #[arg(
        short = 'c',
        long,
        default_value_t = 100,
        help = "Concurrent connections"
    )]
    concurrency: usize,

    #[arg(
        short = 'd',
        long,
        default_value_t = 60,
        help = "Test duration in seconds"
    )]
    duration: u64,

    #[arg(
        short = 'b',
        long,
        default_value_t = 1,
        help = "Bytes sent on each throttled write after the initial request line"
    )]
    chunk_bytes: usize,

    #[arg(
        short = 'i',
        long,
        default_value_t = 1000,
        help = "Interval between throttled writes in milliseconds"
    )]
    interval_ms: u64,

    #[arg(
        long,
        default_value_t = 10,
        help = "TCP/TLS connect timeout in seconds"
    )]
    connect_timeout: u64,

    #[arg(
        long,
        default_value_t = 4096,
        help = "Maximum accepted URL path/query bytes"
    )]
    max_path_bytes: usize,
}

#[derive(Clone, Debug)]
struct Target {
    scheme: Scheme,
    host: String,
    port: u16,
    authority: String,
    path_and_query: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Scheme {
    Http,
    Https,
}

#[derive(Default)]
struct Stats {
    started: AtomicU64,
    connected: AtomicU64,
    failed: AtomicU64,
    bytes_sent: AtomicU64,
    write_errors: AtomicU64,
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();
    validate_args(&args)?;

    let target = parse_target(&args.url, args.max_path_bytes)?;
    let stats = Arc::new(Stats::default());
    let deadline = Instant::now() + Duration::from_secs(args.duration);
    let interval = Duration::from_millis(args.interval_ms);
    let chunk = vec![b'a'; args.chunk_bytes];
    let connect_timeout = Duration::from_secs(args.connect_timeout);

    println!(
        "target={}://{}:{}{} concurrency={} duration={}s chunk_bytes={} interval_ms={}",
        match target.scheme {
            Scheme::Http => "http",
            Scheme::Https => "https",
        },
        target.host,
        target.port,
        target.path_and_query,
        args.concurrency,
        args.duration,
        args.chunk_bytes,
        args.interval_ms
    );

    let started_at = Instant::now();
    let mut workers = Vec::with_capacity(args.concurrency);

    for id in 0..args.concurrency {
        let worker_target = target.clone();
        let worker_stats = Arc::clone(&stats);
        let worker_chunk = chunk.clone();

        workers.push(tokio::spawn(async move {
            run_worker(
                id,
                worker_target,
                deadline,
                interval,
                worker_chunk,
                connect_timeout,
                worker_stats,
            )
            .await;
        }));
    }

    for worker in workers {
        let _ = worker.await;
    }

    let elapsed = started_at.elapsed().as_secs_f64();
    let bytes_sent = stats.bytes_sent.load(Ordering::Relaxed);
    println!();
    println!("summary");
    println!("started={}", stats.started.load(Ordering::Relaxed));
    println!("connected={}", stats.connected.load(Ordering::Relaxed));
    println!("failed={}", stats.failed.load(Ordering::Relaxed));
    println!(
        "write_errors={}",
        stats.write_errors.load(Ordering::Relaxed)
    );
    println!("bytes_sent={bytes_sent}");
    println!("elapsed_sec={elapsed:.2}");
    println!(
        "send_rate_Bps={:.2}",
        bytes_sent as f64 / elapsed.max(0.001)
    );

    Ok(())
}

fn validate_args(args: &Args) -> Result<()> {
    if args.concurrency == 0 {
        bail!("concurrency must be greater than 0");
    }
    if args.duration == 0 {
        bail!("duration must be greater than 0");
    }
    if args.chunk_bytes == 0 {
        bail!("chunk-bytes must be greater than 0");
    }
    if args.interval_ms == 0 {
        bail!("interval-ms must be greater than 0");
    }
    if args.connect_timeout == 0 {
        bail!("connect-timeout must be greater than 0");
    }
    Ok(())
}

fn parse_target(raw_url: &str, max_path_bytes: usize) -> Result<Target> {
    let url = Url::parse(raw_url).context("invalid URL")?;
    let scheme = match url.scheme() {
        "http" => Scheme::Http,
        "https" => Scheme::Https,
        other => bail!("unsupported URL scheme: {other}; only http and https are supported"),
    };

    let host = url
        .host_str()
        .ok_or_else(|| anyhow!("URL must contain a host"))?
        .to_string();
    let port = url
        .port_or_known_default()
        .ok_or_else(|| anyhow!("URL must contain a port or known http/https default port"))?;

    let mut path_and_query = url.path().to_string();
    if path_and_query.is_empty() {
        path_and_query.push('/');
    }
    if let Some(query) = url.query() {
        path_and_query.push('?');
        path_and_query.push_str(query);
    }
    if path_and_query.len() > max_path_bytes {
        bail!(
            "URL path/query is {} bytes, above max-path-bytes={}",
            path_and_query.len(),
            max_path_bytes
        );
    }

    let authority = match url.port() {
        Some(explicit_port) => format!("{host}:{explicit_port}"),
        None => host.clone(),
    };

    Ok(Target {
        scheme,
        host,
        port,
        authority,
        path_and_query,
    })
}

async fn run_worker(
    id: usize,
    target: Target,
    deadline: Instant,
    interval: Duration,
    chunk: Vec<u8>,
    connect_timeout: Duration,
    stats: Arc<Stats>,
) {
    while Instant::now() < deadline {
        stats.started.fetch_add(1, Ordering::Relaxed);

        match connect_and_send(&target, deadline, interval, &chunk, connect_timeout, &stats).await {
            Ok(()) => {}
            Err(err) => {
                stats.failed.fetch_add(1, Ordering::Relaxed);
                if id == 0 {
                    eprintln!("connection error: {err:#}");
                }
                sleep(Duration::from_millis(100)).await;
            }
        }
    }
}

async fn connect_and_send(
    target: &Target,
    deadline: Instant,
    interval: Duration,
    chunk: &[u8],
    connect_timeout: Duration,
    stats: &Stats,
) -> Result<()> {
    let tcp = timeout(
        connect_timeout,
        TcpStream::connect((target.host.as_str(), target.port)),
    )
    .await
    .context("connect timed out")?
    .context("tcp connect failed")?;

    tcp.set_nodelay(true).context("failed to set TCP_NODELAY")?;

    match target.scheme {
        Scheme::Http => send_slow_request(tcp, target, deadline, interval, chunk, stats).await,
        Scheme::Https => {
            let connector = native_tls::TlsConnector::builder()
                .build()
                .context("failed to build TLS connector")?;
            let connector = TlsConnector::from(connector);
            let tls = timeout(connect_timeout, connector.connect(&target.host, tcp))
                .await
                .context("TLS handshake timed out")?
                .context("TLS handshake failed")?;
            send_slow_request(tls, target, deadline, interval, chunk, stats).await
        }
    }
}

async fn send_slow_request<S>(
    mut stream: S,
    target: &Target,
    deadline: Instant,
    interval: Duration,
    chunk: &[u8],
    stats: &Stats,
) -> Result<()>
where
    S: AsyncWrite + Unpin,
{
    let prefix = format!(
        "POST {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: lianjieshu/0.1\r\nContent-Type: application/octet-stream\r\nContent-Length: 1000000000\r\nConnection: keep-alive\r\n\r\n",
        target.path_and_query, target.authority
    );

    write_counted(&mut stream, prefix.as_bytes(), stats).await?;
    stats.connected.fetch_add(1, Ordering::Relaxed);

    while Instant::now() < deadline {
        if let Err(err) = write_counted(&mut stream, chunk, stats).await {
            if err.kind() != ErrorKind::BrokenPipe && err.kind() != ErrorKind::ConnectionReset {
                stats.write_errors.fetch_add(1, Ordering::Relaxed);
            }
            break;
        }
        sleep(interval).await;
    }

    let _ = stream.shutdown().await;
    Ok(())
}

async fn write_counted<S>(stream: &mut S, bytes: &[u8], stats: &Stats) -> std::io::Result<()>
where
    S: AsyncWrite + Unpin,
{
    stream.write_all(bytes).await?;
    stats
        .bytes_sent
        .fetch_add(bytes.len() as u64, Ordering::Relaxed);
    Ok(())
}
