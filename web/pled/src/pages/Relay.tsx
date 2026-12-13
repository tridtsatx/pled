import { CopyCommand } from "../components/Shared";
import { Block, Code, DocPage, DocSection, Facts } from "./Doc";

const DOCKER_RUN = "docker run -d --restart=always -p 8080:8080 pled-relay";

export default function Relay() {
  return (
    <DocPage
      title="Run your own relay"
      lead="Remote control lets you drive your sessions from a phone or another computer. Your daemon and the other device both connect out to a relay, which pairs them and forwards bytes. Everything is end-to-end encrypted, so the relay only sees ciphertext. The public relay is wss://rc.pled.sh/v1/relay; you can run your own."
    >
      <DocSection title="What the relay is">
        <p>
          One small static binary, open source in the repository. It keeps rooms in memory, needs no database and stores nothing of your sessions. Run it if you want the relay's metadata (room names, message sizes, timing, addresses) on a machine you control.
        </p>
        <p>
          Optionally it also stores opt-in <a className="link" href="/telemetry">telemetry</a> reports and counts active installs (<Code>POST</Code> and <Code>GET /v1/alive</Code>), only when you give it a directory for them. The count keeps one random daily token and its last-seen time per install, at most a million of them, and a small snapshot file so it survives a restart.
        </p>
      </DocSection>

      <DocSection title="1. Get it">
        <p>
          The release binary is a static <Code>pled-relay-&lt;version&gt;-x86_64-linux-musl</Code> with a <Code>.sha256</Code> next to it, listed at <a className="link" href="/download/">pled.sh/download/</a>. Or build from source, or use Docker, from a checkout of the repository.
        </p>
        <Block>{`# from source
cargo build --release -p pled-harness-relay
PLED_RELAY_BIND=0.0.0.0:8080 ./target/release/pled-relay

# or Docker
docker build -f crates/pled-harness-relay/Dockerfile -t pled-relay .`}</Block>
        <CopyCommand command={DOCKER_RUN} />
        <p>
          The image is <Code>FROM scratch</Code>, runs as uid 65532 and has a built-in healthcheck. Without Docker, run the binary under systemd or any supervisor. <Code>GET /healthz</Code> answers <Code>ok</Code>.
        </p>
      </DocSection>

      <DocSection title="2. Configure (optional)">
        <p>
          Every setting is an environment variable or a flag of the same meaning (<Code>--help</Code> lists them). The defaults suit a small private relay. Set <Code>PLED_RELAY_LOG=info</Code> for logs.
        </p>
        <Facts
          rows={[
            [<Code>PLED_RELAY_BIND</Code>, <>Address to listen on. Default <Code>0.0.0.0:8080</Code>.</>],
            [
              <Code>PLED_RELAY_TRUSTED_PROXY</Code>,
              <>
                Comma-separated IPs or CIDRs of your reverse proxy. Only from these peers is <Code>X-Forwarded-For</Code> believed, so per-address limits see the real client. Default: none.
              </>,
            ],
            [<Code>PLED_RELAY_MAX_ROOMS</Code>, "Rooms in memory. Default 1024."],
            [<Code>PLED_RELAY_MAX_DEVICES</Code>, "Devices per room. Default 8."],
            [<Code>PLED_RELAY_MAX_CONNS_PER_IP</Code>, "Concurrent connections per client address. Default 16."],
            [<Code>PLED_RELAY_MAX_FRAME</Code>, "Largest frame in bytes. Default 1 MiB."],
            [
              <Code>PLED_RELAY_RATE_FRAMES</Code>,
              <>
                Sustained frames per second per connection. Default 200, burst 400 (<Code>PLED_RELAY_BURST_FRAMES</Code>).
              </>,
            ],
            [
              <Code>PLED_RELAY_RATE_BYTES</Code>,
              <>
                Sustained bytes per second per connection. Default 8 MiB, burst 16 MiB (<Code>PLED_RELAY_BURST_BYTES</Code>).
              </>,
            ],
            [<Code>PLED_RELAY_IDLE_SECS</Code>, "Silence before a connection is closed. Default 70."],
            [<Code>PLED_RELAY_PING_SECS</Code>, "The relay's ping interval. Default 25."],
            [
              <Code>PLED_RELAY_TELEMETRY_DIR</Code>,
              "Optional. A directory to store opt-in telemetry reports in, one small file per id, plus the active-install snapshot. Unset: the telemetry and active-install routes are off.",
            ],
            [
              <Code>PLED_RELAY_DOWNLOADS_DIR</Code>,
              <>
                Optional. A directory of binaries to serve under <Code>/download/</Code>. Unset: off.
              </>,
            ],
          ]}
        />
      </DocSection>

      <DocSection title="3. Put it behind TLS">
        <p>
          Devices connect with <Code>wss://</Code>, so terminate TLS in a reverse proxy that passes WebSocket upgrades and does not time out an idle socket early. nginx:
        </p>
        <Block>{`location /v1/relay {
    proxy_pass http://127.0.0.1:8080;
    proxy_http_version 1.1;
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection "upgrade";
    proxy_set_header X-Forwarded-For $remote_addr;
    proxy_read_timeout 3600s;
}`}</Block>
        <p>
          Then set <Code>PLED_RELAY_TRUSTED_PROXY=127.0.0.1</Code>. The relay trusts only the right-most <Code>X-Forwarded-For</Code> entry, which the proxy appends, so use <Code>$remote_addr</Code>, not <Code>$proxy_add_x_forwarded_for</Code>. Caddy: <Code>reverse_proxy 127.0.0.1:8080</Code>, upgrades are automatic. HAProxy: a plain <Code>mode http</Code> backend with <Code>timeout tunnel 1h</Code>.
        </p>
      </DocSection>

      <DocSection title="4. Point Pled Harness at it">
        <p>
          In Settings, Remote, set the relay URL, or edit <Code>config.toml</Code>:
        </p>
        <Block>{`[remote]
relay_url = "wss://relay.example.com/v1/relay"`}</Block>
        <p>Pair your devices again afterwards: the pairing code carries the relay address.</p>
      </DocSection>
    </DocPage>
  );
}
