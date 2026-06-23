# network-connection-count

`network-connection-count` 是一个使用 Rust 编写的 HTTP/HTTPS 链接数测试工具。

工具会按指定并发数建立连接，并通过限制每次发送的请求字节数和发送间隔，让请求保持更长时间，从而观察目标服务在慢速请求场景下的连接维持能力。

## 构建

```powershell
cargo build --release
```

构建后的可执行文件：

```powershell
.\target\release\lianjieshu.exe
```

## 基本用法

```powershell
.\target\release\lianjieshu.exe --url http://127.0.0.1:8080/test -c 100 -d 60 -b 1 -i 1000
```

含义：

- `--url http://127.0.0.1:8080/test`：目标 URL，支持 `http` 和 `https`
- `-c 100`：并发连接数为 100
- `-d 60`：测试持续 60 秒
- `-b 1`：每次慢速发送 1 字节
- `-i 1000`：每 1000 毫秒发送一次

## 参数说明

| 参数 | 默认值 | 说明 |
| --- | --- | --- |
| `-u, --url <URL>` | 必填 | 目标 URL，例如 `http://127.0.0.1:8080/test` |
| `-c, --concurrency <N>` | `100` | 并发连接数 |
| `-d, --duration <SECONDS>` | `60` | 测试持续时间，单位秒 |
| `-b, --chunk-bytes <BYTES>` | `1` | 初始请求头发送完成后，每次继续发送的字节数 |
| `-i, --interval-ms <MS>` | `1000` | 每次发送之间的间隔，单位毫秒 |
| `--connect-timeout <SECONDS>` | `10` | TCP/TLS 连接超时时间，单位秒 |
| `--max-path-bytes <BYTES>` | `4096` | URL path/query 最大允许字节数 |
| `-h, --help` | - | 查看帮助 |

## 示例

测试 HTTP 服务，100 并发，持续 1 分钟：

```powershell
.\target\release\lianjieshu.exe -u http://example.com/api -c 100 -d 60
```

测试 HTTPS 服务，500 并发，每 2 秒发送 1 字节：

```powershell
.\target\release\lianjieshu.exe -u https://example.com/upload -c 500 -d 120 -b 1 -i 2000
```

提高发送速率，每 100 毫秒发送 16 字节：

```powershell
.\target\release\lianjieshu.exe -u http://127.0.0.1:8080/test -c 200 -d 30 -b 16 -i 100
```

## 输出说明

运行结束后会输出类似内容：

```text
summary
started=3
connected=3
failed=0
write_errors=0
bytes_sent=558
elapsed_sec=2.04
send_rate_Bps=273.72
```

字段含义：

- `started`：尝试建立连接的次数
- `connected`：成功建立连接并发送初始请求头的次数
- `failed`：连接或 TLS 握手失败次数
- `write_errors`：发送过程中出现的非断开类写入错误次数
- `bytes_sent`：总发送字节数
- `elapsed_sec`：实际运行秒数
- `send_rate_Bps`：平均发送速率，单位 Bytes/s

## 注意事项

- 请只对自己拥有或明确授权的服务进行测试。
- 并发数过高可能耗尽本机端口、文件句柄、CPU 或目标服务资源。
- `chunk-bytes` 越小、`interval-ms` 越大，单个连接保持时间越容易拉长。
- HTTPS 连接会进行 TLS 握手，资源消耗高于 HTTP。
- 如果目标服务、代理或防火墙主动关闭慢速请求，`connected` 可能正常，但连接会提前结束。

## 开发检查

```powershell
cargo fmt -- --check
cargo check
cargo build --release
```
