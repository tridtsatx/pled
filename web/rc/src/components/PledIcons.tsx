// 1:1 SVG vector icons ported from crates/pled-harness-gui/src/icons/*.rs.
// All coordinates live in a 24x24 viewBox (pen::VIEW = 24.0) and stroke widths
// scale inversely with rendered size so the visual stroke matches `stroke_px`
// in target pixels at every size, just like pen.rs::into_svg.

import type { ReactNode } from "react";

export interface PledIconProps {
  size?: number;
  className?: string;
  "aria-label"?: string;
}

const VIEW = 24;

function n(v: number): string {
  return (v * VIEW).toFixed(2).replace(/\.00$/, "");
}

function line(x1: number, y1: number, x2: number, y2: number): string {
  return `M${n(x1)} ${n(y1)}L${n(x2)} ${n(y2)}`;
}

function rect(x1: number, y1: number, x2: number, y2: number): string {
  return `M${n(x1)} ${n(y1)}L${n(x2)} ${n(y1)}L${n(x2)} ${n(y2)}L${n(x1)} ${n(y2)}Z`;
}

function circle(cx: number, cy: number, r: number): string {
  const rx = n(r);
  const cyS = n(cy);
  return `M${n(cx + r)} ${cyS}A${rx} ${rx} 0 0 1 ${n(cx - r)} ${cyS}A${rx} ${rx} 0 0 1 ${n(cx + r)} ${cyS}`;
}

function StrokeIcon({
  size = 14,
  strokePx = 1.35,
  className,
  "aria-label": ariaLabel,
  children,
}: PledIconProps & { strokePx?: number; children: ReactNode }) {
  const units = Number(((strokePx * VIEW) / Math.max(size, 1)).toFixed(4));
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={units}
      strokeLinecap="round"
      strokeLinejoin="round"
      className={className ? `shrink-0 ${className}` : "shrink-0"}
      aria-hidden={ariaLabel ? undefined : true}
      aria-label={ariaLabel}
      role={ariaLabel ? "img" : undefined}
    >
      {children}
    </svg>
  );
}

// ---------------------------------------------------------------------------
// icons/mod.rs
// ---------------------------------------------------------------------------

const PATH_SIDEBAR_LEFT = `${rect(0.16, 0.16, 0.84, 0.84)}${line(0.38, 0.16, 0.38, 0.84)}`;
export function SidebarLeftIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_SIDEBAR_LEFT} />
    </StrokeIcon>
  );
}

const PATH_SIDEBAR_RIGHT = `${rect(0.16, 0.16, 0.84, 0.84)}${line(0.62, 0.16, 0.62, 0.84)}`;
export function SidebarRightIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_SIDEBAR_RIGHT} />
    </StrokeIcon>
  );
}

// ---------------------------------------------------------------------------
// icons/arrows.rs
// ---------------------------------------------------------------------------

const PATH_CHEVRON_DOWN = `M${n(0.5 - 0.24)} ${n(0.5 - 0.24 * 0.55)}L${n(0.5)} ${n(0.5 + 0.24 * 0.55)}L${n(0.5 + 0.24)} ${n(0.5 - 0.24 * 0.55)}`;
const PATH_CHEVRON_RIGHT = `M${n(0.5 - 0.24 * 0.55)} ${n(0.5 - 0.24)}L${n(0.5 + 0.24 * 0.55)} ${n(0.5)}L${n(0.5 - 0.24 * 0.55)} ${n(0.5 + 0.24)}`;
export function ChevronIcon({ open = false, ...props }: PledIconProps & { open?: boolean }) {
  return (
    <StrokeIcon strokePx={1.5} {...props}>
      <path d={open ? PATH_CHEVRON_DOWN : PATH_CHEVRON_RIGHT} />
    </StrokeIcon>
  );
}

const PATH_ARROW_LEFT = `${line(0.78, 0.5, 0.22, 0.5)}M${n(0.44)} ${n(0.28)}L${n(0.22)} ${n(0.5)}L${n(0.44)} ${n(0.72)}`;
export function ArrowLeftIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_ARROW_LEFT} />
    </StrokeIcon>
  );
}

const PATH_ARROW_RIGHT = `${line(0.22, 0.5, 0.78, 0.5)}M${n(0.56)} ${n(0.28)}L${n(0.78)} ${n(0.5)}L${n(0.56)} ${n(0.72)}`;
export function ArrowRightIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_ARROW_RIGHT} />
    </StrokeIcon>
  );
}

const PATH_ARROW_UP = `${line(0.5, 0.82, 0.5, 0.2)}M${n(0.26)} ${n(0.44)}L${n(0.5)} ${n(0.2)}L${n(0.74)} ${n(0.44)}`;
export function ArrowUpIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_ARROW_UP} />
    </StrokeIcon>
  );
}

const PATH_ARROW_DOWN = `${line(0.5, 0.18, 0.5, 0.8)}M${n(0.26)} ${n(0.56)}L${n(0.5)} ${n(0.8)}L${n(0.74)} ${n(0.56)}`;
export function ArrowDownIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_ARROW_DOWN} />
    </StrokeIcon>
  );
}

const PATH_ARROW_UP_RIGHT = `${line(0.26, 0.74, 0.74, 0.26)}M${n(0.36)} ${n(0.26)}L${n(0.74)} ${n(0.26)}L${n(0.74)} ${n(0.64)}`;
export function ArrowUpRightIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.4} {...props}>
      <path d={PATH_ARROW_UP_RIGHT} />
    </StrokeIcon>
  );
}

const PATH_ENTER = `M${n(0.76)} ${n(0.22)}L${n(0.76)} ${n(0.58)}L${n(0.24)} ${n(0.58)}M${n(0.4)} ${n(0.42)}L${n(0.24)} ${n(0.58)}L${n(0.4)} ${n(0.74)}`;
export function EnterIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.5} {...props}>
      <path d={PATH_ENTER} />
    </StrokeIcon>
  );
}

const PATH_REFRESH = `M${n(0.78)} ${n(0.36)}Q${n(0.5)} ${n(0.12)} ${n(0.24)} ${n(0.38)}Q${n(0.16)} ${n(0.68)} ${n(0.52)} ${n(0.8)}Q${n(0.7)} ${n(0.8)} ${n(0.78)} ${n(0.64)}M${n(0.78)} ${n(0.18)}L${n(0.78)} ${n(0.38)}L${n(0.58)} ${n(0.38)}`;
export function RefreshIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_REFRESH} />
    </StrokeIcon>
  );
}

// ---------------------------------------------------------------------------
// icons/files.rs
// ---------------------------------------------------------------------------

const PATH_FILE_TEXT = `M${n(0.24)} ${n(0.14)}L${n(0.58)} ${n(0.14)}L${n(0.78)} ${n(0.34)}L${n(0.78)} ${n(0.86)}L${n(0.24)} ${n(0.86)}Z${line(0.36, 0.48, 0.66, 0.48)}${line(0.36, 0.66, 0.66, 0.66)}`;
export function FileTextIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_FILE_TEXT} />
    </StrokeIcon>
  );
}

const PATH_FILE_PLUS = `M${n(0.24)} ${n(0.14)}L${n(0.58)} ${n(0.14)}L${n(0.78)} ${n(0.34)}L${n(0.78)} ${n(0.86)}L${n(0.24)} ${n(0.86)}Z${line(0.51, 0.46, 0.51, 0.72)}${line(0.38, 0.59, 0.64, 0.59)}`;
export function FilePlusIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_FILE_PLUS} />
    </StrokeIcon>
  );
}

const PATH_IMAGE = `${rect(0.16, 0.2, 0.84, 0.8)}${circle(0.36, 0.4, 0.07)}M${n(0.16)} ${n(0.7)}L${n(0.42)} ${n(0.52)}L${n(0.6)} ${n(0.66)}L${n(0.72)} ${n(0.58)}L${n(0.84)} ${n(0.68)}`;
export function ImageIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_IMAGE} />
    </StrokeIcon>
  );
}

const PATH_FOLDER = `M${n(0.14)} ${n(0.22)}L${n(0.4)} ${n(0.22)}L${n(0.48)} ${n(0.32)}L${n(0.86)} ${n(0.32)}L${n(0.86)} ${n(0.8)}L${n(0.14)} ${n(0.8)}Z`;
export function FolderIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_FOLDER} />
    </StrokeIcon>
  );
}

const PATH_FOLDER_OPEN = `M${n(0.14)} ${n(0.78)}L${n(0.14)} ${n(0.24)}L${n(0.4)} ${n(0.24)}L${n(0.48)} ${n(0.34)}L${n(0.78)} ${n(0.34)}L${n(0.78)} ${n(0.46)}M${n(0.14)} ${n(0.78)}L${n(0.28)} ${n(0.46)}L${n(0.88)} ${n(0.46)}L${n(0.74)} ${n(0.78)}Z`;
export function FolderOpenIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_FOLDER_OPEN} />
    </StrokeIcon>
  );
}

const PATH_COPY = `${rect(0.34, 0.34, 0.84, 0.84)}M${n(0.16)} ${n(0.64)}L${n(0.16)} ${n(0.16)}L${n(0.64)} ${n(0.16)}`;
export function CopyIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.25} {...props}>
      <path d={PATH_COPY} />
    </StrokeIcon>
  );
}

const PATH_PENCIL = `M${n(0.2)} ${n(0.8)}L${n(0.24)} ${n(0.6)}L${n(0.68)} ${n(0.16)}L${n(0.84)} ${n(0.32)}L${n(0.4)} ${n(0.76)}Z`;
export function PencilIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_PENCIL} />
    </StrokeIcon>
  );
}

const PATH_TRASH = `${line(0.2, 0.28, 0.8, 0.28)}${line(0.38, 0.18, 0.62, 0.18)}M${n(0.28)} ${n(0.28)}L${n(0.32)} ${n(0.84)}L${n(0.68)} ${n(0.84)}L${n(0.72)} ${n(0.28)}`;
export function TrashIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_TRASH} />
    </StrokeIcon>
  );
}

const PATH_SCISSORS = `${circle(0.28, 0.3, 0.11)}${circle(0.28, 0.7, 0.11)}${line(0.36, 0.38, 0.82, 0.76)}${line(0.36, 0.62, 0.82, 0.24)}`;
export function ScissorsIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_SCISSORS} />
    </StrokeIcon>
  );
}

// ---------------------------------------------------------------------------
// icons/objects.rs
// ---------------------------------------------------------------------------

const PATH_SEARCH = `${circle(0.43, 0.43, 0.26)}${line(0.62, 0.62, 0.85, 0.85)}`;
export function SearchIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.4} {...props}>
      <path d={PATH_SEARCH} />
    </StrokeIcon>
  );
}

const PATH_TERMINAL = `${rect(0.14, 0.18, 0.86, 0.82)}M${n(0.3)} ${n(0.38)}L${n(0.46)} ${n(0.5)}L${n(0.3)} ${n(0.62)}${line(0.52, 0.64, 0.7, 0.64)}`;
export function TerminalIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_TERMINAL} />
    </StrokeIcon>
  );
}

const PATH_GIT_BRANCH = `${circle(0.3, 0.24, 0.1)}${circle(0.3, 0.76, 0.1)}${circle(0.72, 0.36, 0.1)}${line(0.3, 0.34, 0.3, 0.66)}${line(0.3, 0.58, 0.72, 0.46)}`;
export function GitBranchIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_GIT_BRANCH} />
    </StrokeIcon>
  );
}

const PATH_GLOBE = `${circle(0.5, 0.5, 0.36)}${line(0.14, 0.5, 0.86, 0.5)}${line(0.5, 0.14, 0.5, 0.86)}`;
export function GlobeIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.3} {...props}>
      <path d={PATH_GLOBE} />
    </StrokeIcon>
  );
}

const PATH_HIERARCHY = `${circle(0.5, 0.24, 0.1)}${circle(0.25, 0.76, 0.1)}${circle(0.75, 0.76, 0.1)}M${n(0.5)} ${n(0.34)}L${n(0.5)} ${n(0.5)}L${n(0.25)} ${n(0.5)}L${n(0.25)} ${n(0.66)}M${n(0.5)} ${n(0.5)}L${n(0.75)} ${n(0.5)}L${n(0.75)} ${n(0.66)}`;
export function HierarchyIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.3} {...props}>
      <path d={PATH_HIERARCHY} />
    </StrokeIcon>
  );
}

const PATH_PHONE = `${rect(0.3, 0.12, 0.7, 0.88)}${line(0.44, 0.76, 0.56, 0.76)}`;
export function PhoneIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_PHONE} />
    </StrokeIcon>
  );
}

const PATH_PLUG = `${line(0.38, 0.16, 0.38, 0.36)}${line(0.62, 0.16, 0.62, 0.36)}${rect(0.28, 0.36, 0.72, 0.64)}${line(0.5, 0.64, 0.5, 0.86)}`;
export function PlugIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_PLUG} />
    </StrokeIcon>
  );
}

const PATH_BULB = `${circle(0.5, 0.38, 0.22)}${line(0.4, 0.68, 0.6, 0.68)}${line(0.42, 0.8, 0.58, 0.8)}`;
export function BulbIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_BULB} />
    </StrokeIcon>
  );
}

const PATH_QUESTION = `M${n(0.16)} ${n(0.2)}L${n(0.84)} ${n(0.2)}L${n(0.84)} ${n(0.68)}L${n(0.46)} ${n(0.68)}L${n(0.26)} ${n(0.84)}L${n(0.26)} ${n(0.68)}L${n(0.16)} ${n(0.68)}ZM${n(0.42)} ${n(0.36)}L${n(0.5)} ${n(0.32)}L${n(0.58)} ${n(0.38)}L${n(0.5)} ${n(0.46)}L${n(0.5)} ${n(0.5)}${line(0.5, 0.57, 0.5, 0.59)}`;
export function QuestionIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.4} {...props}>
      <path d={PATH_QUESTION} />
    </StrokeIcon>
  );
}

const PATH_MESSAGES = `M${n(0.14)} ${n(0.2)}L${n(0.76)} ${n(0.2)}L${n(0.76)} ${n(0.64)}L${n(0.4)} ${n(0.64)}L${n(0.22)} ${n(0.8)}L${n(0.22)} ${n(0.64)}L${n(0.14)} ${n(0.64)}Z${line(0.34, 0.4, 0.56, 0.4)}`;
export function MessagesIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_MESSAGES} />
    </StrokeIcon>
  );
}

const PATH_COMMAND = `${rect(0.34, 0.34, 0.66, 0.66)}${circle(0.24, 0.24, 0.1)}${circle(0.76, 0.24, 0.1)}${circle(0.24, 0.76, 0.1)}${circle(0.76, 0.76, 0.1)}`;
export function CommandIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_COMMAND} />
    </StrokeIcon>
  );
}

const PATH_SLASH = `${rect(0.16, 0.16, 0.84, 0.84)}${line(0.6, 0.3, 0.4, 0.7)}`;
export function SlashIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.4} {...props}>
      <path d={PATH_SLASH} />
    </StrokeIcon>
  );
}

const PATH_SPARKLES = `M${n(0.5)} ${n(0.14)}L${n(0.58)} ${n(0.42)}L${n(0.86)} ${n(0.5)}L${n(0.58)} ${n(0.58)}L${n(0.5)} ${n(0.86)}L${n(0.42)} ${n(0.58)}L${n(0.14)} ${n(0.5)}L${n(0.42)} ${n(0.42)}Z`;
export function SparklesIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_SPARKLES} />
    </StrokeIcon>
  );
}

const PATH_SETTINGS = `${line(0.16, 0.32, 0.84, 0.32)}${circle(0.38, 0.32, 0.09)}${line(0.16, 0.68, 0.84, 0.68)}${circle(0.64, 0.68, 0.09)}`;
export function SettingsIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_SETTINGS} />
    </StrokeIcon>
  );
}

const PATH_CPU = `${rect(0.24, 0.24, 0.76, 0.76)}${rect(0.4, 0.4, 0.6, 0.6)}${line(0.38, 0.12, 0.38, 0.24)}${line(0.38, 0.76, 0.38, 0.88)}${line(0.12, 0.38, 0.24, 0.38)}${line(0.76, 0.38, 0.88, 0.38)}${line(0.62, 0.12, 0.62, 0.24)}${line(0.62, 0.76, 0.62, 0.88)}${line(0.12, 0.62, 0.24, 0.62)}${line(0.76, 0.62, 0.88, 0.62)}`;
export function CpuIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_CPU} />
    </StrokeIcon>
  );
}

const PATH_KEYBOARD = `${rect(0.12, 0.26, 0.88, 0.74)}${line(0.26, 0.42, 0.26, 0.46)}${line(0.42, 0.42, 0.42, 0.46)}${line(0.58, 0.42, 0.58, 0.46)}${line(0.74, 0.42, 0.74, 0.46)}${line(0.3, 0.6, 0.7, 0.6)}`;
export function KeyboardIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_KEYBOARD} />
    </StrokeIcon>
  );
}

const PATH_CLOCK = `${circle(0.5, 0.5, 0.36)}M${n(0.5)} ${n(0.3)}L${n(0.5)} ${n(0.5)}L${n(0.66)} ${n(0.58)}`;
export function ClockIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.4} {...props}>
      <path d={PATH_CLOCK} />
    </StrokeIcon>
  );
}

const PATH_LAYERS = `M${n(0.5)} ${n(0.16)}L${n(0.84)} ${n(0.34)}L${n(0.5)} ${n(0.52)}L${n(0.16)} ${n(0.34)}ZM${n(0.16)} ${n(0.52)}L${n(0.5)} ${n(0.7)}L${n(0.84)} ${n(0.52)}M${n(0.16)} ${n(0.68)}L${n(0.5)} ${n(0.86)}L${n(0.84)} ${n(0.68)}`;
export function LayersIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_LAYERS} />
    </StrokeIcon>
  );
}

export const DESKTOP_CLOUD_PATH = `M${n(0.26)} ${n(0.74)}L${n(0.74)} ${n(0.74)}Q${n(0.88)} ${n(0.56)} ${n(0.72)} ${n(0.44)}Q${n(0.56)} ${n(0.2)} ${n(0.36)} ${n(0.36)}Q${n(0.12)} ${n(0.52)} ${n(0.26)} ${n(0.74)}Z`;
export function CloudIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={DESKTOP_CLOUD_PATH} />
    </StrokeIcon>
  );
}

const PATH_SERVER = `${rect(0.16, 0.2, 0.84, 0.46)}${rect(0.16, 0.56, 0.84, 0.82)}${line(0.28, 0.33, 0.34, 0.33)}${line(0.28, 0.69, 0.34, 0.69)}`;
export function ServerIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_SERVER} />
    </StrokeIcon>
  );
}

const PATH_BRAIN = `${line(0.5, 0.22, 0.5, 0.78)}M${n(0.5)} ${n(0.24)}Q${n(0.18)} ${n(0.24)} ${n(0.22)} ${n(0.5)}Q${n(0.18)} ${n(0.76)} ${n(0.5)} ${n(0.76)}M${n(0.5)} ${n(0.24)}Q${n(0.82)} ${n(0.24)} ${n(0.78)} ${n(0.5)}Q${n(0.82)} ${n(0.76)} ${n(0.5)} ${n(0.76)}`;
export function BrainIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.3} {...props}>
      <path d={PATH_BRAIN} />
    </StrokeIcon>
  );
}

const PATH_EYE = `M${n(0.14)} ${n(0.5)}Q${n(0.5)} ${n(0.2)} ${n(0.86)} ${n(0.5)}Q${n(0.5)} ${n(0.8)} ${n(0.14)} ${n(0.5)}${circle(0.5, 0.5, 0.11)}`;
export function EyeIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.3} {...props}>
      <path d={PATH_EYE} />
    </StrokeIcon>
  );
}

const PATH_EYE_OFF = `${PATH_EYE}${line(0.2, 0.2, 0.8, 0.8)}`;
export function EyeOffIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.3} {...props}>
      <path d={PATH_EYE_OFF} />
    </StrokeIcon>
  );
}

const PATH_BOLT = `M${n(0.56)} ${n(0.14)}L${n(0.24)} ${n(0.54)}L${n(0.48)} ${n(0.54)}L${n(0.44)} ${n(0.86)}L${n(0.76)} ${n(0.46)}L${n(0.52)} ${n(0.46)}Z`;
export function BoltIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_BOLT} />
    </StrokeIcon>
  );
}

const PATH_TOOL = `M${n(0.58)} ${n(0.16)}L${n(0.52)} ${n(0.28)}L${n(0.62)} ${n(0.38)}L${n(0.72)} ${n(0.48)}L${n(0.84)} ${n(0.42)}L${n(0.8)} ${n(0.54)}L${n(0.6)} ${n(0.54)}L${n(0.28)} ${n(0.84)}L${n(0.16)} ${n(0.72)}L${n(0.46)} ${n(0.4)}L${n(0.46)} ${n(0.2)}Z`;
export function ToolIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_TOOL} />
    </StrokeIcon>
  );
}

// ---------------------------------------------------------------------------
// icons/status.rs
// ---------------------------------------------------------------------------

const PATH_CHECK = `M${n(0.18)} ${n(0.52)}L${n(0.42)} ${n(0.76)}L${n(0.84)} ${n(0.26)}`;
export function CheckIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.5} {...props}>
      <path d={PATH_CHECK} />
    </StrokeIcon>
  );
}

const PATH_X = `${line(0.24, 0.24, 0.76, 0.76)}${line(0.76, 0.24, 0.24, 0.76)}`;
export function XIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.5} {...props}>
      <path d={PATH_X} />
    </StrokeIcon>
  );
}

const PATH_PLUS = `${line(0.5, 0.2, 0.5, 0.8)}${line(0.2, 0.5, 0.8, 0.5)}`;
export function PlusIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.5} {...props}>
      <path d={PATH_PLUS} />
    </StrokeIcon>
  );
}

const PATH_MINUS = line(0.22, 0.5, 0.78, 0.5);
export function MinusIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.5} {...props}>
      <path d={PATH_MINUS} />
    </StrokeIcon>
  );
}

const PATH_CIRCLE = circle(0.5, 0.5, 0.34);
export function CircleIcon({ strokePx = 1.4, ...props }: PledIconProps & { strokePx?: number }) {
  return (
    <StrokeIcon strokePx={strokePx} {...props}>
      <path d={PATH_CIRCLE} />
    </StrokeIcon>
  );
}

const PATH_MINUS_CIRCLE = `${circle(0.5, 0.5, 0.36)}${line(0.34, 0.5, 0.66, 0.5)}`;
export function MinusCircleIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_MINUS_CIRCLE} />
    </StrokeIcon>
  );
}

const PATH_BAN = `${circle(0.5, 0.5, 0.36)}${line(0.25, 0.25, 0.75, 0.75)}`;
export function BanIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_BAN} />
    </StrokeIcon>
  );
}

const PATH_STOP = rect(0.24, 0.24, 0.76, 0.76);
export function StopIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.4} {...props}>
      <path d={PATH_STOP} />
    </StrokeIcon>
  );
}

const PATH_ALERT_TRIANGLE = `M${n(0.5)} ${n(0.14)}L${n(0.9)} ${n(0.84)}L${n(0.1)} ${n(0.84)}Z${line(0.5, 0.38, 0.5, 0.57)}${line(0.5, 0.7, 0.5, 0.71)}`;
export function AlertTriangleIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.55} {...props}>
      <path d={PATH_ALERT_TRIANGLE} />
    </StrokeIcon>
  );
}

const PATH_INFO = `${circle(0.5, 0.5, 0.36)}${line(0.5, 0.45, 0.5, 0.7)}${line(0.5, 0.31, 0.5, 0.32)}`;
export function InfoIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.4} {...props}>
      <path d={PATH_INFO} />
    </StrokeIcon>
  );
}

const PATH_PAUSE_ALERT = `${circle(0.5, 0.5, 0.36)}${line(0.5, 0.3, 0.5, 0.54)}${line(0.5, 0.66, 0.5, 0.7)}`;
export function PauseAlertIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.4} {...props}>
      <path d={PATH_PAUSE_ALERT} />
    </StrokeIcon>
  );
}

const PATH_SHIELD = `M${n(0.5)} ${n(0.14)}L${n(0.82)} ${n(0.26)}L${n(0.78)} ${n(0.6)}L${n(0.5)} ${n(0.86)}L${n(0.22)} ${n(0.6)}L${n(0.18)} ${n(0.26)}Z`;
export function ShieldIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.4} {...props}>
      <path d={PATH_SHIELD} />
    </StrokeIcon>
  );
}

const PATH_PIN = `M${n(0.36)} ${n(0.12)}L${n(0.64)} ${n(0.12)}L${n(0.6)} ${n(0.42)}L${n(0.76)} ${n(0.58)}L${n(0.24)} ${n(0.58)}L${n(0.4)} ${n(0.42)}Z${line(0.5, 0.58, 0.5, 0.9)}`;
export function PinIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.4} {...props}>
      <path d={PATH_PIN} />
    </StrokeIcon>
  );
}

const PATH_LOCK = `${rect(0.22, 0.46, 0.78, 0.84)}M${n(0.34)} ${n(0.46)}L${n(0.34)} ${n(0.3)}A${n(0.16)} ${n(0.16)} 0 0 1 ${n(0.66)} ${n(0.3)}L${n(0.66)} ${n(0.46)}${line(0.5, 0.6, 0.5, 0.7)}`;
export function LockIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_LOCK} />
    </StrokeIcon>
  );
}

function buildStarPath(): string {
  const cx = 0.5 * VIEW;
  const cy = 0.52 * VIEW;
  const rOuter = 0.4 * VIEW;
  const rInner = 0.18 * VIEW;
  let d = "";
  for (let i = 0; i < 10; i += 1) {
    const angle = -Math.PI / 2 + i * (Math.PI / 5);
    const r = i % 2 === 0 ? rOuter : rInner;
    const x = (cx + Math.cos(angle) * r).toFixed(2);
    const y = (cy + Math.sin(angle) * r).toFixed(2);
    d += `${i === 0 ? "M" : "L"}${x} ${y}`;
  }
  return `${d}Z`;
}
const PATH_STAR = buildStarPath();
export function StarIcon({
  filled = false,
  size = 14,
  className,
  "aria-label": ariaLabel,
}: PledIconProps & { filled?: boolean }) {
  if (filled) {
    return (
      <svg
        width={size}
        height={size}
        viewBox="0 0 24 24"
        fill="currentColor"
        fillRule="evenodd"
        className={className ? `shrink-0 ${className}` : "shrink-0"}
        aria-hidden={ariaLabel ? undefined : true}
        aria-label={ariaLabel}
        role={ariaLabel ? "img" : undefined}
      >
        <path d={PATH_STAR} />
      </svg>
    );
  }
  return (
    <StrokeIcon strokePx={1.35} size={size} className={className} aria-label={ariaLabel}>
      <path d={PATH_STAR} />
    </StrokeIcon>
  );
}

const PATH_FLAME = `M${n(0.5)} ${n(0.92)}Q${n(0.17)} ${n(0.92)} ${n(0.17)} ${n(0.64)}Q${n(0.17)} ${n(0.46)} ${n(0.33)} ${n(0.3)}Q${n(0.33)} ${n(0.44)} ${n(0.43)} ${n(0.52)}Q${n(0.4)} ${n(0.24)} ${n(0.6)} ${n(0.06)}Q${n(0.62)} ${n(0.26)} ${n(0.74)} ${n(0.4)}Q${n(0.83)} ${n(0.5)} ${n(0.83)} ${n(0.64)}Q${n(0.83)} ${n(0.92)} ${n(0.5)} ${n(0.92)}Z`;
export function FlameIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.4} {...props}>
      <path d={PATH_FLAME} />
    </StrokeIcon>
  );
}

// ---------------------------------------------------------------------------
// Matching web-only controls (same 24x24 viewBox & 1.35px round stroke style)
// ---------------------------------------------------------------------------

const PATH_DOTS_THREE = `${circle(0.22, 0.5, 0.055)}${circle(0.5, 0.5, 0.055)}${circle(0.78, 0.5, 0.055)}`;
export function DotsThreeIcon(props: PledIconProps) {
  const { size = 16, className, "aria-label": ariaLabel } = props;
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="currentColor"
      className={className ? `shrink-0 ${className}` : "shrink-0"}
      aria-hidden={ariaLabel ? undefined : true}
      aria-label={ariaLabel}
      role={ariaLabel ? "img" : undefined}
    >
      <path d={PATH_DOTS_THREE} />
    </svg>
  );
}

const PATH_PAPERCLIP = "M19.5 11.4L11.1 19.8a5.2 5.2 0 0 1-7.3-7.3l8.7-8.7a3.4 3.4 0 0 1 4.8 4.8l-8.6 8.6a1.7 1.7 0 0 1-2.4-2.4l7.8-7.8";
export function PaperclipIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_PAPERCLIP} />
    </StrokeIcon>
  );
}

const PATH_ARCHIVE = `${rect(0.14, 0.18, 0.86, 0.36)}${rect(0.2, 0.36, 0.8, 0.82)}${line(0.4, 0.56, 0.6, 0.56)}`;
export function ArchiveIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_ARCHIVE} />
    </StrokeIcon>
  );
}

const PATH_UNARCHIVE = `${rect(0.14, 0.18, 0.86, 0.36)}${rect(0.2, 0.36, 0.8, 0.82)}${line(0.5, 0.72, 0.5, 0.48)}M${n(0.39)} ${n(0.57)}L${n(0.5)} ${n(0.46)}L${n(0.61)} ${n(0.57)}`;
export function UnarchiveIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_UNARCHIVE} />
    </StrokeIcon>
  );
}

const PATH_PIN_OFF = `${PATH_PIN}${line(0.18, 0.18, 0.82, 0.82)}`;
export function PinOffIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.4} {...props}>
      <path d={PATH_PIN_OFF} />
    </StrokeIcon>
  );
}

const PATH_DOWNLOAD = `${line(0.5, 0.18, 0.5, 0.68)}M${n(0.3)} ${n(0.48)}L${n(0.5)} ${n(0.68)}L${n(0.7)} ${n(0.48)}${line(0.2, 0.84, 0.8, 0.84)}`;
export function DownloadIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_DOWNLOAD} />
    </StrokeIcon>
  );
}

const PATH_CAMERA = `M${n(0.16)} ${n(0.34)}L${n(0.32)} ${n(0.34)}L${n(0.39)} ${n(0.22)}L${n(0.61)} ${n(0.22)}L${n(0.68)} ${n(0.34)}L${n(0.84)} ${n(0.34)}L${n(0.84)} ${n(0.8)}L${n(0.16)} ${n(0.8)}Z${circle(0.5, 0.56, 0.14)}`;
export function CameraIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.35} {...props}>
      <path d={PATH_CAMERA} />
    </StrokeIcon>
  );
}

const PATH_CHECK_CIRCLE = `${circle(0.5, 0.5, 0.36)}M${n(0.34)} ${n(0.52)}L${n(0.46)} ${n(0.64)}L${n(0.68)} ${n(0.38)}`;
export function CheckCircleIcon(props: PledIconProps) {
  return (
    <StrokeIcon strokePx={1.4} {...props}>
      <path d={PATH_CHECK_CIRCLE} />
    </StrokeIcon>
  );
}
