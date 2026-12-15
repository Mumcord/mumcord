import type { TFunction } from "i18next";
import type {
  ConnectionReport,
  InstallReport,
  MetricsReport,
  ShareReport,
  SystemReport,
  VoiceReport,
} from "../../api";

/** One line of "What Mumcord sends" (#908): a readable name and the value as sent. */
export interface PreviewRow {
  label: string;
  value: string;
}

/** A titled block of rows, e.g. "System" or one screen share. */
export interface PreviewGroup {
  kind: "system" | "voice" | "connection" | "share";
  title: string;
  rows: PreviewRow[];
}

type T = TFunction<"settings">;

const OS_NAMES: Record<string, string> = {
  windows: "Windows",
  macos: "macOS",
  linux: "Linux",
  freebsd: "FreeBSD",
};
const ARCH_NAMES: Record<string, string> = { x86_64: "x86-64", aarch64: "ARM64" };

/** Formats values for one language: numbers, units and durations. */
class Formatter {
  private readonly number: Intl.NumberFormat;

  constructor(
    private readonly t: T,
    locale: string,
  ) {
    this.number = new Intl.NumberFormat(locale, { maximumFractionDigits: 1 });
  }

  count(value: number): string {
    return this.number.format(value);
  }

  ms(value: number): string {
    return this.t("whatsSent.units.ms", { value: this.count(value) });
  }

  percent(value: number): string {
    return this.t("whatsSent.units.percent", { value: this.count(value) });
  }

  kbps(value: number): string {
    return this.t("whatsSent.units.kbps", { value: this.count(value) });
  }

  duration(totalSeconds: number): string {
    const seconds = Math.max(0, Math.round(totalSeconds));
    if (seconds < 60) return this.t("whatsSent.units.seconds", { seconds });
    const hours = Math.floor(seconds / 3600);
    const minutes = Math.floor((seconds % 3600) / 60);
    return hours === 0
      ? this.t("whatsSent.units.minutes", { minutes })
      : this.t("whatsSent.units.hoursMinutes", { hours, minutes });
  }
}

/**
 * Collects rows and leaves out every value the report does not carry: the dialog shows exactly
 * the fields that are sent, nothing more.
 */
class Rows {
  readonly rows: PreviewRow[] = [];

  constructor(private readonly t: T) {}

  add<V>(field: string, value: V | null | undefined, format: (value: V) => string): void {
    if (value === null || value === undefined) return;
    this.rows.push({ label: this.t(`whatsSent.fields.${field}`), value: format(value) });
  }
}

const text = (value: string) => value;

function osName(os: string, version?: string | null): string {
  const name = OS_NAMES[os] ?? os;
  return version === null || version === undefined || version === "" ? name : `${name} ${version}`;
}

function archName(arch: string): string {
  return ARCH_NAMES[arch] ?? arch;
}

/** The install or update report: version, system and whether it is an update. */
export function installRows(report: InstallReport, t: T): PreviewRow[] {
  const rows = new Rows(t);
  rows.add("appVersion", report.app_version, text);
  rows.add("os", report.os, (os) => osName(os));
  rows.add("arch", report.arch, archName);
  rows.add("kind", report.kind, (kind) =>
    kind === "update" && report.from_version
      ? t("whatsSent.values.update", { version: report.from_version })
      : t(`whatsSent.values.${kind}`),
  );
  return rows.rows;
}

function systemRows(system: SystemReport, t: T, f: Formatter): PreviewRow[] {
  const rows = new Rows(t);
  rows.add("appVersion", system.app_version, text);
  rows.add("os", system.os, (os) => osName(os, system.os_version));
  rows.add("osDistro", system.os_distro, text);
  rows.add("arch", system.arch, archName);
  rows.add("cpu", system.cpu, text);
  rows.add("cpuModel", system.cpu_model, text);
  rows.add("ram", system.ram_gb, (gb) => t("whatsSent.units.gigabytes", { value: f.count(gb) }));
  rows.add("gpu", system.gpu, text);
  rows.add("gpuModel", system.gpu_model, text);
  return rows.rows;
}

function voiceRows(voice: VoiceReport, t: T, f: Formatter): PreviewRow[] {
  const rows = new Rows(t);
  rows.add("transport", voice.transport, (transport) => transport.toUpperCase());
  rows.add("latency", voice.latency_ms, (ms) => f.ms(ms));
  rows.add("totalLatency", voice.total_latency_ms, (ms) => f.ms(ms));
  rows.add("packetLoss", voice.packet_loss_pct, (pct) => f.percent(pct));
  rows.add("jitterBuffer", voice.jitter_buffer_ms, (ms) => f.ms(ms));
  rows.add("sendBitrate", voice.send_bitrate_kbps, (kbps) => f.kbps(kbps));
  rows.add("serverLimit", voice.server_limit_kbps, (kbps) => f.kbps(kbps));
  rows.add("audioHealth", voice.audio_health, (health) =>
    ["good", "medium", "poor"].includes(health) ? t(`whatsSent.values.${health}`) : health,
  );
  rows.add("audioIssue", voice.audio_issue, text);
  rows.add("dropouts", voice.dropouts, (n) => f.count(n));
  rows.add("lateFrames", voice.late_frames, (n) => f.count(n));
  rows.add("concealedFrames", voice.concealed_frames, (n) => f.count(n));
  rows.add("processingAvg", voice.processing_avg_ms, (ms) => f.ms(ms));
  rows.add("processingMax", voice.processing_max_ms, (ms) => f.ms(ms));
  rows.add("realtimeAudio", voice.realtime_audio, (on) =>
    t(on ? "whatsSent.values.yes" : "whatsSent.values.no"),
  );
  return rows.rows;
}

function connectionRows(connection: ConnectionReport, t: T, f: Formatter): PreviewRow[] {
  const rows = new Rows(t);
  rows.add("duration", connection.duration_s, (s) => f.duration(s));
  rows.add("reconnects", connection.reconnects, (n) => f.count(n));
  rows.add(
    "errorCodes",
    connection.error_codes !== undefined && connection.error_codes.length > 0
      ? connection.error_codes
      : null,
    (codes) => codes.join(", "),
  );
  rows.add("mumpeer", connection.mumpeer_version, text);
  rows.add("mumbot", connection.mumbot_version, text);
  return rows.rows;
}

function shareRows(share: ShareReport, t: T, f: Formatter): PreviewRow[] {
  const rows = new Rows(t);
  rows.add("codec", share.codec, (codec) => codec.toUpperCase());
  const { height, fps } = share;
  rows.add(
    "video",
    height !== null && height !== undefined && fps !== null && fps !== undefined
      ? { height, fps }
      : null,
    (video) => t("whatsSent.units.video", video),
  );
  rows.add("encoder", share.encoder, (encoder) => t(`whatsSent.values.${encoder}`));
  rows.add("droppedFrames", share.dropped_frames_pct, (pct) => f.percent(pct));
  rows.add("duration", share.duration_s, (s) => f.duration(s));
  return rows.rows;
}

/** The usage measurement in blocks: system, voice, connection and each share, when present. */
export function metricsGroups(report: MetricsReport, t: T, locale: string): PreviewGroup[] {
  const f = new Formatter(t, locale);
  const groups: PreviewGroup[] = [
    { kind: "system", title: t("whatsSent.groups.system"), rows: systemRows(report.system, t, f) },
  ];
  if (report.voice) {
    groups.push({
      kind: "voice",
      title: t("whatsSent.groups.voice"),
      rows: voiceRows(report.voice, t, f),
    });
  }
  if (report.connection) {
    groups.push({
      kind: "connection",
      title: t("whatsSent.groups.connection"),
      rows: connectionRows(report.connection, t, f),
    });
  }
  for (const share of report.shares ?? []) {
    groups.push({
      kind: "share",
      title: t(`whatsSent.groups.${share.kind}`),
      rows: shareRows(share, t, f),
    });
  }
  return groups.filter((group) => group.rows.length > 0);
}
