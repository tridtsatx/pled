import { Code, DocPage, DocSection, Facts } from "./Doc";

export default function Telemetry() {
  return (
    <DocPage
      title="Telemetry"
      lead="Two independent switches on the welcome page and in Settings → Privacy. Usage reports are off by default. The active-install count is on by default; its request body contains just a random daily token."
    >
      <DocSection title="The active-install count">
        <p>
          The number in the site header, "active users today", comes from a heartbeat. When a client attaches or a turn starts, the daemon can send a request to <Code>https://pled.sh/v1/alive</Code>. Turn off <Code>telemetry.heartbeat</Code> to stop these requests without changing usage reports.
        </p>
        <Facts
          rows={[
            [
              "What is sent",
              <>
                One random 128-bit token (32 hex digits), generated locally and replaced each UTC day. No report id, User-Agent, app version or OS. Turning the heartbeat off deletes the private file containing the token and the next allowed attempt time.
              </>,
            ],
            [
              "What the server keeps",
              "The relay periodically saves a snapshot of tokens and last-seen times to disk so the count survives restarts. It counts only tokens seen in the last 24 hours. No address or headers are saved with them.",
            ],
            [
              "What it can and cannot tell",
              "It can count how many different tokens appeared in the last 24 hours. It cannot link today's token to yesterday's, so it cannot follow an install over time. Someone active across UTC midnight can count twice for a while.",
            ],
            [
              "When it is sent",
              "At most one attempt per hour across all windows, including failures, restarts and UTC midnight. Repeated failures can delay the next attempt further. There is no timer: an idle daemon sends nothing.",
            ],
          ]}
        />
        <p>
          As with any HTTP request, the server sees your network address. The relay uses separate in-memory counters to limit requests per address in hourly windows.
        </p>
      </DocSection>

      <DocSection title="What an opted-in Pled Harness sends">
        <p>One small report about once a day, made of counts and coarse facts. This is the whole list.</p>
        <Facts
          rows={[
            ["Period", "When the period it covers started and ended."],
            [
              "The build",
              <>
                The version, short commit and release variant (<Code>v2</Code>, <Code>v3</Code>, <Code>v4</Code>, <Code>musl</Code>, <Code>macos</Code> or <Code>dev</Code>). The kinds of frontend used: desktop app, terminal UI, editor (ACP), one-shot run or remote. No window or device ids.
              </>,
            ],
            [
              "Your system",
              "Operating system and kernel release, distribution id, C library and its version when known, display type, CPU level and a fixed short list of CPU features, number of cores, and RAM rounded to whole GiB.",
            ],
            [
              "Models",
              <>
                Turn and failure counts by provider and model on built-in endpoints. Custom providers, overridden endpoints and local deployments are grouped under <Code>custom</Code> for both names.
              </>,
            ],
            [
              "Tools",
              <>
                For each built-in tool: how many calls, and how many failed. MCP and plugin tools are counted as <Code>mcp</Code> and <Code>plugin</Code>, never by name.
              </>,
            ],
            ["Shell commands", "Only how many ran and how many failed."],
            [
              "Errors",
              <>
                How often each kind of error happened, by its fixed name such as <Code>provider_rate_limited</Code>.
              </>,
            ],
            ["Crashes", "Where in the agent's own source code a crash happened (file and line), the version, and when."],
          ]}
        />
      </DocSection>

      <DocSection title="What it never sends">
        <p>
          Your prompts, replies or code. File paths or project names. The commands you run or any tool arguments. Error messages. Your hostname, user name, or IP address. Your API keys or provider addresses.
        </p>
        <p>
          Unlike heartbeats, report and deletion requests include a User-Agent with product, version, OS, architecture and build variant if set. The relay records the product edition and receipt time with the report, not the header or your address.
        </p>
      </DocSection>

      <DocSection title="Your id, your data">
        <p>
          When you turn telemetry on, Pled Harness makes a random 256-bit id (64 hex digits). The id is the only key: there is no account and nothing links it to you.
        </p>
        <p>
          The local welcome page and Settings → Privacy show your link at <Code>https://pled.sh/telemetry/&lt;your id&gt;</Code>. Keep it private: anyone with the link can view and delete all reports for that id. Paired clients do not receive it. Generating a new id in Settings does not delete the old reports.
        </p>
      </DocSection>

      <DocSection title="Retention">
        <p>
          Reports expire after 180 days. The relay keeps at most 500 reports or 2 MiB per id, whichever comes first. Deleting reports does not disable future reports or affect the independent heartbeat.
        </p>
      </DocSection>
    </DocPage>
  );
}
