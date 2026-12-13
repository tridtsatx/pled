import { CopyCommand, INSTALL, INSTALL_WINDOWS, SITE_HOST } from "../components/Shared";
import { Block, Code, DocPage, DocSection } from "./Doc";

export default function Windows() {
  return (
    <DocPage
      title="Windows and WSL2"
      lead={
        <>
          Windows is in beta. The native build runs the whole agent on Windows: the daemon, the desktop
          app, the headless CLI and the shell tool. WSL2 stays an option when a project needs the Linux
          toolchain. The native install first, then two setups with WSL2.
        </>
      }
    >
      <DocSection title="The native Windows build">
        <p>
          PowerShell, no admin:
        </p>
        <CopyCommand command={INSTALL_WINDOWS} />
        <p>
          It installs <Code>%LOCALAPPDATA%\Programs\Pled\pled.exe</Code>, adds it to your user PATH and
          to the Start menu, and registers it in Installed apps. The desktop app (<Code>pled</Code>)
          starts the daemon in the background on first use;{" "}
          <Code>pled service install</Code> starts it at logon instead.
        </p>
        <p>
          The shell tool runs commands in rush-p, our bash-compatible brush fork, with common utilities
          (grep, sed, find, jq and more) built in, so neither Git Bash nor WSL is needed. Windows
          programs such as <Code>git</Code>, <Code>cargo</Code> or <Code>npm</Code> run from it as usual.
        </p>
      </DocSection>

      <DocSection title="Setup 1: everything inside WSL2">
        <p>
          Run Pled inside your WSL2 distribution, where it is the Linux build. Open Windows Terminal
          (or any WSL shell) and use the Linux command:
        </p>
        <CopyCommand command={INSTALL} />
        <p>
          Keep projects on the Linux filesystem, under <Code>~/…</Code>, not under <Code>/mnt/c</Code>.
          Files on the Windows drive go through a slow translation layer: builds are much slower there,
          and file watching is unreliable, so the agent may miss edits.
        </p>
        <p>
          The daemon keeps your sessions, so it should outlive the terminal. <Code>pled service install</Code>{" "}
          sets it up as a systemd user service, which needs systemd inside WSL2. It is off by default;
          turn it on in <Code>/etc/wsl.conf</Code>:
        </p>
        <Block>{`[boot]
systemd=true`}</Block>
        <p>
          Then <Code>wsl --shutdown</Code> from PowerShell (this closes every WSL2 window) and open a new
          shell. After that:
        </p>
        <Block>{`pled service install
pled service status`}</Block>
        <p>
          Without systemd, run <Code>pled serve --detach</Code> from your shell profile instead, or start
          the daemon by running <Code>pled run</Code> with a prompt. The desktop app needs a graphical
          display such as WSLg.
        </p>
      </DocSection>

      <DocSection title="Setup 2: the Windows client, the daemon in WSL2 or on a VPS">
        <p>
          The desktop app on Windows can drive a Pled Harness on another machine through the relay, the
          same way a phone does. The daemon keeps one outbound connection, so no port is opened. Start
          with the daemon on the host machine (inside WSL2, or on a VPS):
        </p>
        <CopyCommand command="pled remote pair" />
        <p>
          This turns remote control on if it was off, waits for the relay, and prints a QR code and a
          pairing code, valid for 10 minutes, one device, one use. Then on Windows:
        </p>
        <CopyCommand command="pled --remote" />
        <p>
          A bare <Code>--remote</Code> uses the only paired host, or asks for the pairing code. With a name,{" "}
          <Code>pled --remote NAME</Code>, it picks one of several. It starts no local daemon. Once paired,
          the same command reconnects with the saved identity.
        </p>
        <p>Manage the paired devices from a terminal where the daemon runs:</p>
        <Block>{`pled remote devices          # list paired devices
pled remote revoke <name|id>  # forget one and end its session`}</Block>
      </DocSection>

      <DocSection title="Notes">
        <p>
          The install page is <Code>https://{SITE_HOST}</Code>. The same command with{" "}
          <Code>sh -s -- update</Code> or <Code>sh -s -- uninstall</Code> updates or removes a Linux
          install. On Windows, <Code>pled update</Code> updates it, and Installed apps removes it.
        </p>
        <p>
          The native shell supports background jobs (<Code>&amp;</Code>, <Code>$!</Code>,{" "}
          <Code>jobs</Code>, <Code>disown</Code>), <Code>wait</Code>, and process substitution
          (<Code>&lt;(…)</Code>, <Code>&gt;(…)</Code>). Save <Code>$!</Code> to wait for a particular
          substitution; close any write descriptor you kept open before waiting for its consumer.
        </p>
        <p>
          rush-p emulates signals inside the shell: traps, one <Code>CHLD</Code> notification per
          completed child, and signals while <Code>read</Code> blocks. A trapped signal runs its handler
          and read continues by default; POSIX mode returns status 128 + signal instead. An untrapped
          terminating signal ends it. <Code>kill 0</Code> signals the shell's group;{" "}
          <Code>kill -0 PID</Code> only probes whether a target exists. A builtin writing to a closed
          pipe raises emulated <Code>SIGPIPE</Code>: by default the producer ends with status 141,
          or its PIPE trap/ignore disposition applies. Console Ctrl-Break reaches the shell as TERM.
        </p>
        <p>
          Final stdout and stderr are capped at 1 MiB per stream destination per command, with a
          truncation marker; merged streams share a budget. Excess output is drained. Intermediate
          pipeline data and file redirections are not cut; command substitution has a separate 32 MiB cap.
        </p>
        <p>
          This is not full Bash or POSIX terminal job control. Stop/resume signals are unsupported,
          some utility options differ, and arbitrary Windows programs cannot receive Unix signals.
          For native background programs, HUP/INT/QUIT/TERM use Ctrl-Break followed by a Job Object
          fallback; KILL and other processes' termination may act directly. Use WSL2 for scripts that need Linux
          signal or terminal behavior.
        </p>
      </DocSection>
    </DocPage>
  );
}
