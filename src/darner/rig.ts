import { PRESET_KEY, getPresetRows, type PresetId } from './settings';

export const VENDOR_NVIDIA = 0x10de;
export const VENDOR_AMD = 0x1002;
export const VENDOR_INTEL = 0x8086;

export const UPLOAD_HEAP_BUILD = 26080;
export const BAR_SMALL_MB = 256;
const FRAMEGEN_VRAM_MB = 2300;
const COMMIT_COMFORT_MB = 32 * 1024;
const COMMIT_TIGHT_MB = 26 * 1024;
const RAM_16_GB_MB = 16 * 1024 + 512;
const RAM_32_GB_MB = 32 * 1024 + 512;

export type GpuVendor = 'NVIDIA' | 'AMD' | 'Intel' | 'other';
export type ResizableBarState = 'on' | 'off' | 'unknown';
export type UploadHeapsState = 'yes' | 'no' | 'unknown';
export type TierNumber = 0 | 1 | 2 | 3 | 4;

export interface GpuSpec {
  name: string;
  vendorId: number;
  dedicatedMb: number;
  budgetMb: number | null;
}

export interface MonitorSpec {
  width: number;
  height: number;
  refreshHz: number;
}

export interface HardwareProfile {
  gpu: GpuSpec | null;
  rebar: ResizableBarState;
  windowsBuild: number | null;
  ramMb: number;
  commitFreeMb: number;
  hags: boolean | null;
  monitor: MonitorSpec | null;
}

export interface PerStartSwitch {
  key: string;
  value: string;
  reason: string;
}

export interface RigRecommendation {
  tier: TierNumber;
  budgetTier: TierNumber;
  budgetMb: number;
  budgetKnown: boolean;
  rtxSeries: number | null;
  isWorkstation: boolean;
  isLaptop: boolean;
  base: Exclude<PresetId, 'custom'>;
  preset: PresetId;
  settings: Array<[string, string]>;
  reasons: string[];
  notes: string[];
  uploadHeaps: {
    state: UploadHeapsState;
    reason: string;
  };
  perStart: PerStartSwitch[];
}

export interface HardwarePreset {
  id: string;
  label: string;
  subtitle: string;
  hardware: HardwareProfile;
}

export const SAMPLE_HARDWARE_PRESETS: HardwarePreset[] = [
  {
    id: 'rtx-5080',
    label: 'RTX 5080 · 16 GB · 4K 144Hz',
    subtitle: 'Tier 3/4 Ada+Blackwell desktop with HAGS and ReBAR',
    hardware: {
      gpu: {
        name: 'NVIDIA GeForce RTX 5080',
        vendorId: VENDOR_NVIDIA,
        dedicatedMb: 16384,
        budgetMb: 15286,
      },
      rebar: 'on',
      windowsBuild: 26100,
      ramMb: 65536,
      commitFreeMb: 48000,
      hags: true,
      monitor: { width: 3840, height: 2160, refreshHz: 144 },
    },
  },
  {
    id: 'rtx-4090',
    label: 'RTX 4090 · 24 GB · 4K 120Hz',
    subtitle: '20 GB+ budget tier with 4K display and 64 GB RAM',
    hardware: {
      gpu: {
        name: 'NVIDIA GeForce RTX 4090',
        vendorId: VENDOR_NVIDIA,
        dedicatedMb: 24576,
        budgetMb: 22929,
      },
      rebar: 'on',
      windowsBuild: 26100,
      ramMb: 65536,
      commitFreeMb: 52000,
      hags: true,
      monitor: { width: 3840, height: 2160, refreshHz: 120 },
    },
  },
  {
    id: 'rtx-4070-super',
    label: 'RTX 4070 SUPER · 12 GB · 1440p 165Hz',
    subtitle: 'Tier 2 budget (11.2 GB) with 2x DLSS FG',
    hardware: {
      gpu: {
        name: 'NVIDIA GeForce RTX 4070 SUPER',
        vendorId: VENDOR_NVIDIA,
        dedicatedMb: 12288,
        budgetMb: 11464,
      },
      rebar: 'on',
      windowsBuild: 26100,
      ramMb: 32768,
      commitFreeMb: 30000,
      hags: true,
      monitor: { width: 2560, height: 1440, refreshHz: 165 },
    },
  },
  {
    id: 'rtx-3090',
    label: 'RTX 3090 · 24 GB · 1440p 144Hz',
    subtitle: 'Demonstrates RTX 30 series cap to Tier 2',
    hardware: {
      gpu: {
        name: 'NVIDIA GeForce RTX 3090',
        vendorId: VENDOR_NVIDIA,
        dedicatedMb: 24576,
        budgetMb: 22929,
      },
      rebar: 'on',
      windowsBuild: 22631,
      ramMb: 32768,
      commitFreeMb: 36000,
      hags: true,
      monitor: { width: 2560, height: 1440, refreshHz: 144 },
    },
  },
  {
    id: 'rtx-2070-super',
    label: 'RTX 2070 SUPER · 8 GB · 1080p 60Hz (Measured)',
    subtitle: 'Darner baseline measured Tier 1 rig, ReBAR off',
    hardware: {
      gpu: {
        name: 'NVIDIA GeForce RTX 2070 SUPER',
        vendorId: VENDOR_NVIDIA,
        dedicatedMb: 8192,
        budgetMb: 7400,
      },
      rebar: 'off',
      windowsBuild: 19045,
      ramMb: 32768,
      commitFreeMb: 24000,
      hags: false,
      monitor: { width: 1920, height: 1080, refreshHz: 60 },
    },
  },
  {
    id: 'rtx-4060-laptop',
    label: 'RTX 4060 Laptop GPU · 8 GB · 16 GB RAM',
    subtitle: 'Laptop + 16 GB RAM caps to Tier 1, FG off',
    hardware: {
      gpu: {
        name: 'NVIDIA GeForce RTX 4060 Laptop GPU',
        vendorId: VENDOR_NVIDIA,
        dedicatedMb: 8192,
        budgetMb: 7200,
      },
      rebar: 'on',
      windowsBuild: 26100,
      ramMb: 16384,
      commitFreeMb: 20000,
      hags: true,
      monitor: { width: 1920, height: 1080, refreshHz: 144 },
    },
  },
  {
    id: 'amd-rx-7800-xt',
    label: 'AMD Radeon RX 7800 XT · 16 GB · 1440p 144Hz',
    subtitle: 'Non-DLSS card falls back to Series S 1280x720 -> 1080p',
    hardware: {
      gpu: {
        name: 'AMD Radeon RX 7800 XT',
        vendorId: VENDOR_AMD,
        dedicatedMb: 16384,
        budgetMb: 15286,
      },
      rebar: 'on',
      windowsBuild: 26100,
      ramMb: 32768,
      commitFreeMb: 38000,
      hags: true,
      monitor: { width: 2560, height: 1440, refreshHz: 144 },
    },
  },
];

function formatGb(mb: number): string {
  return `${(mb / 1024).toFixed(1)} GB`;
}

export function vendorName(vendorId: number): GpuVendor {
  if (vendorId === VENDOR_NVIDIA) return 'NVIDIA';
  if (vendorId === VENDOR_AMD) return 'AMD';
  if (vendorId === VENDOR_INTEL) return 'Intel';
  return 'other';
}

function lettersAndDigits(name: string): string {
  return name.replace(/[^a-zA-Z0-9]/g, ' ').toUpperCase();
}

/**
 * Exact port of `darner_gpu::streamline::rtx_model`.
 */
export function rtxModel(name: string): number | null {
  const clean = lettersAndDigits(name);
  const at = clean.indexOf('RTX');
  if (at === -1) return null;
  let rest = clean.slice(at + 3).trimStart();
  for (const mark of ['TM ', 'R ']) {
    if (rest.startsWith(mark)) {
      rest = rest.slice(mark.length).trimStart();
    }
  }
  const match = /^(\d{4})/.exec(rest);
  if (!match) return null;
  return Number.parseInt(match[1], 10);
}

/**
 * Exact port of `darner_gpu::streamline::rtx_generation`.
 * Returns `{ series, workstation }` or `null`.
 */
export function rtxGeneration(
  name: string,
  vendorId: number = VENDOR_NVIDIA
): { series: number; workstation: boolean } | null {
  if (vendorId !== VENDOR_NVIDIA) return null;
  const clean = lettersAndDigits(name);
  const words = clean.split(/\s+/).filter(Boolean);
  const at = words.findIndex((w) => w.startsWith('RTX'));
  if (at === -1) return null;
  const has = (w: string) => words.includes(w);

  if (has('BLACKWELL') || words[at + 1] === 'PRO') {
    return { series: 50, workstation: true };
  }
  if (has('ADA')) {
    return { series: 40, workstation: true };
  }
  const next = words[at + 1];
  if (next && next.startsWith('A') && /^A\d/.test(next)) {
    return { series: 30, workstation: true };
  }

  const model = rtxModel(name);
  if (model === null) return null;
  if (has('QUADRO')) {
    return { series: 20, workstation: true };
  }
  return { series: Math.floor(model / 100), workstation: false };
}

export function isLaptopGpu(name: string): boolean {
  return name.toLowerCase().includes('laptop');
}

export function budgetOrEstimate(gpu: GpuSpec): { budgetMb: number; known: boolean } {
  if (gpu.budgetMb !== null && gpu.budgetMb > 0) {
    return { budgetMb: gpu.budgetMb, known: true };
  }
  return {
    budgetMb: Math.floor((gpu.dedicatedMb * 933) / 1000),
    known: false,
  };
}

export function tierOfBudget(mb: number): TierNumber {
  if (mb < 5500) return 0;
  if (mb < 9000) return 1;
  if (mb < 14000) return 2;
  if (mb < 20000) return 3;
  return 4;
}

export function tierRangeLabel(tier: TierNumber): string {
  switch (tier) {
    case 0:
      return 'under 5.5 GB';
    case 1:
      return '5.5 to 9 GB';
    case 2:
      return '9 to 14 GB';
    case 3:
      return '14 to 20 GB';
    case 4:
      return '20 GB and more';
  }
}

export function tierBasePreset(tier: TierNumber): Exclude<PresetId, 'custom'> {
  switch (tier) {
    case 0:
      return 'ultra';
    case 1:
      return 'low';
    case 2:
      return 'medium';
    case 3:
      return 'veryhigh';
    case 4:
      return 'max';
  }
}

export function tierBasis(tier: TierNumber): string {
  switch (tier) {
    case 0:
      return 'player reports (4-6 GB laptops, 9-20 fps), not measured';
    case 1:
      return 'measured on an 8 GB RTX 2070 SUPER; player reports agree';
    case 2:
      return 'player reports (12 GB cards), not measured';
    case 3:
      return 'play-rig picks (two runs on an RTX 4080 16 GB) and player reports';
    case 4:
      return 'estimate from 24 GB player reports, not measured';
  }
}

/**
 * Exact port of `darner_gpu::rig::upload_heaps`.
 */
export function evaluateUploadHeaps(
  windowsBuild: number | null,
  rebar: ResizableBarState
): { state: UploadHeapsState; reason: string } {
  if (windowsBuild === null || windowsBuild <= 0) {
    return { state: 'unknown', reason: 'Windows build number is not known.' };
  }
  if (windowsBuild < UPLOAD_HEAP_BUILD) {
    return {
      state: 'no',
      reason: `Windows build ${windowsBuild} is too old for GPU upload heaps (needs ${UPLOAD_HEAP_BUILD}+).`,
    };
  }
  if (rebar === 'on') {
    return {
      state: 'yes',
      reason: `Windows build ${windowsBuild} and Resizable BAR enabled (driver also decides).`,
    };
  }
  if (rebar === 'off') {
    return {
      state: 'no',
      reason: `Windows build ${windowsBuild} supports GPU upload heaps, but Resizable BAR is off.`,
    };
  }
  return {
    state: 'unknown',
    reason: `Windows build ${windowsBuild} supports GPU upload heaps; Resizable BAR state is unknown.`,
  };
}

/**
 * Exact port of `darner_gpu::rig::per_start`.
 */
export function computePerStartSwitches(
  hw: HardwareProfile,
  framegenX: number
): PerStartSwitch[] {
  const out: PerStartSwitch[] = [];
  if (framegenX >= 2 && hw.gpu && hw.gpu.dedicatedMb > 0) {
    const budget = hw.gpu.dedicatedMb * 0.933;
    const rawPercent = Math.floor((100.0 * (budget - FRAMEGEN_VRAM_MB)) / budget);
    const percent = Math.max(80, Math.min(90, rawPercent));
    if (percent > 80) {
      const keptGb = (((100 - percent) * budget) / 100.0 / 1024.0).toFixed(1);
      const cardGb = Math.round(hw.gpu.dedicatedMb / 1024);
      out.push({
        key: 'DARNER_TEXTURE_ROOM_PERCENT',
        value: String(percent),
        reason: `${cardGb} GB card: about ${keptGb} GB reserved for frame generation instead of 20%.`,
      });
    }
  }

  if (hw.commitFreeMb > 0) {
    const freeGb = Math.round((hw.commitFreeMb / 1024) * 10) / 10;
    const tightGb = COMMIT_TIGHT_MB / 1024;
    const comfortGb = COMMIT_COMFORT_MB / 1024;
    if (freeGb < tightGb) {
      out.push({
        key: 'DARNER_PIPELINE_WORKERS',
        value: '2',
        reason: `Only ${freeGb.toFixed(1)} GB commit free (under ${tightGb} GB): cap pipeline workers to 2.`,
      });
    } else if (freeGb < comfortGb) {
      out.push({
        key: 'DARNER_PIPELINE_WORKERS',
        value: '4',
        reason: `${freeGb.toFixed(1)} GB commit free (under ${comfortGb} GB): cap pipeline workers to 4.`,
      });
    }
  }
  return out;
}

/**
 * Exact port of `darner_gpu::rig::recommend`.
 */
export function recommendRig(hw: HardwareProfile): RigRecommendation {
  const reasons: string[] = [];
  const notes: string[] = [];

  const { budgetMb, known: budgetKnown } = hw.gpu
    ? budgetOrEstimate(hw.gpu)
    : { budgetMb: 0, known: false };
  const budgetTier = tierOfBudget(budgetMb);

  if (!hw.gpu) {
    reasons.push(`No card found -> Tier ${budgetTier} (${tierRangeLabel(budgetTier)})`);
  } else if (budgetKnown) {
    reasons.push(
      `${formatGb(budgetMb)} video memory budget -> Tier ${budgetTier} (${tierRangeLabel(budgetTier)})`
    );
  } else {
    reasons.push(
      `${formatGb(budgetMb)} estimated video memory budget (93.3% of ${formatGb(hw.gpu.dedicatedMb)}) -> Tier ${budgetTier} (${tierRangeLabel(budgetTier)})`
    );
  }

  const rtx = hw.gpu ? rtxGeneration(hw.gpu.name, hw.gpu.vendorId) : null;
  const laptop = hw.gpu ? isLaptopGpu(hw.gpu.name) : false;

  let tier: TierNumber = budgetTier;
  const cap = (most: TierNumber, why: string) => {
    if (tier > most) {
      tier = most;
      reasons.push(`${why} -> capped at Tier ${most}`);
    }
  };

  if (hw.ramMb > 0 && hw.ramMb <= RAM_16_GB_MB) {
    cap(
      1,
      `${formatGb(hw.ramMb)} system RAM: 16 GB PCs sat near 10 fps and crashed in the city regardless of GPU`
    );
  }
  if (laptop) {
    cap(1, 'Laptop GPU: 8 GB laptops capped near 6.6 GB usable budget and stuttered');
  }

  if (rtx && rtx.series <= 30) {
    cap(
      2,
      `RTX ${rtx.series} series: frame rate follows GPU generation more than VRAM (a 24 GB RTX 3090 ran like an 8 GB card)`
    );
  } else if (hw.gpu && !rtx && hw.gpu.vendorId !== VENDOR_NVIDIA) {
    cap(2, `${vendorName(hw.gpu.vendorId)} card: conservative Tier 2 cap due to limited player telemetry`);
  } else if (hw.gpu && !rtx) {
    cap(2, 'NVIDIA card without RTX: no DLSS support');
  }

  const base = tierBasePreset(tier);
  const baseRows = getPresetRows(base) ?? [];
  const rows: Array<[string, string]> = baseRows.map(([k, v]) => [k, v]);

  const setRow = (key: string, value: string) => {
    const existing = rows.find((entry) => entry[0] === key);
    if (existing) {
      existing[1] = value;
    } else {
      rows.push([key, value]);
    }
  };

  reasons.push(`Tier ${tier}: starts from ${base.toUpperCase()} preset (${tierBasis(tier)})`);

  if (tier === 0 && rtx) {
    setRow('DARNER_MENU_S_RES', '360');
    setRow('DARNER_MENU_DLSS', 'ultraperformance');
    reasons.push(
      'Tier 0: Series S at 640x360 with DLSS Ultra Performance and low textures (4-6 GB laptop target)'
    );
  } else if (tier === 2) {
    reasons.push(
      'Tier 2: Series S default (Series X crashed at boot on 12 GB 4070 SUPER and hung near budget on 12 GB 5070)'
    );
  } else if (tier === 3) {
    setRow('DARNER_MENU_DLSS', 'quality');
    reasons.push('Tier 3: DLSS Quality selected (matching play-rig defaults)');
  }

  const monitorHeight = hw.monitor && hw.monitor.height > 0 ? hw.monitor.height : null;
  if (tier >= 3) {
    let targetRes: string;
    if (monitorHeight !== null && monitorHeight < 1440) {
      targetRes = '1080to1440';
    } else if (monitorHeight !== null && monitorHeight < 2160) {
      targetRes = '1440';
    } else if (tier === 4) {
      targetRes = '4k';
    } else {
      targetRes = '1440';
    }
    const currentRes = rows.find(([k]) => k === 'DARNER_MENU_RES')?.[1];
    if (currentRes !== targetRes) {
      setRow('DARNER_MENU_RES', targetRes);
      reasons.push(
        monitorHeight !== null
          ? `Series X picture ${targetRes}: matched to ${monitorHeight}p monitor height`
          : `Series X picture ${targetRes}`
      );
    }
  }

  const rtRow = rows.find(([k]) => k === 'DARNER_MENU_RT');
  if (rtRow && rtRow[1] !== 'off') {
    setRow('DARNER_MENU_RT', 'off');
    reasons.push(
      'Ray tracing disabled by default: caused DXGI device removed across most card classes (opt-in via F1)'
    );
  }

  if (hw.gpu && rtx) {
    reasons.push(
      `RTX ${rtx.series} series${rtx.workstation ? ' workstation' : ''}: NVIDIA DLSS enabled`
    );
  } else {
    setRow('DARNER_MENU_CONSOLE', 'series-s');
    setRow('DARNER_MENU_S_RES', '720');
    setRow('DARNER_MENU_DLSS', 'off');
    const what = !hw.gpu
      ? 'No GPU selected'
      : hw.gpu.vendorId === VENDOR_NVIDIA
      ? 'NVIDIA card without RTX'
      : `${vendorName(hw.gpu.vendorId)} card`;
    reasons.push(
      `${what}: no DLSS, so locked to Series S 1280x720 with 1920x1080 output (other Series S sizes require DLSS)`
    );
  }

  const extra: Array<[string, string]> = [];
  let framegenX = 0;

  if (rtx && rtx.series >= 40) {
    if (hw.hags !== true) {
      extra.push(['DARNER_MENU_FRAMEGEN', '0']);
      reasons.push(
        `RTX ${rtx.series} series: frame generation off because Windows GPU scheduling (HAGS) is off`
      );
    } else if (tier < 2) {
      extra.push(['DARNER_MENU_FRAMEGEN', '0']);
      reasons.push(
        `RTX ${rtx.series} series: frame generation off at Tier ${tier} (its ~2.3 GB overhead starves textures under 9 GB)`
      );
    } else {
      framegenX = 2;
      extra.push(['DARNER_MENU_FRAMEGEN', '2']);
      extra.push(['DARNER_MENU_FG_TYPE', 'auto']);
      reasons.push(`RTX ${rtx.series} series with HAGS enabled: DLSS frame generation 2X`);
    }
  } else if (rtx) {
    extra.push(['DARNER_MENU_FRAMEGEN', '0']);
    reasons.push(
      `RTX ${rtx.series} series: frame generation off (no native DLSS FG; AMD FSR 3 or MFG Unlocker mod remain opt-ins in F1)`
    );
  } else {
    extra.push(['DARNER_MENU_FRAMEGEN', '0']);
    reasons.push('Frame generation off (AMD FSR 3 requires DLSS upscaling enabled)');
  }

  if (hw.monitor && hw.monitor.refreshHz >= 100) {
    extra.push(['DARNER_MENU_FPS', '1000']);
    reasons.push(`No frame rate cap: ${hw.monitor.refreshHz} Hz monitor exceeds native render rate`);
  }

  const uploadHeaps = evaluateUploadHeaps(hw.windowsBuild, hw.rebar);
  notes.push(`GPU upload heaps (${uploadHeaps.state}): ${uploadHeaps.reason}`);
  notes.push(
    'Expect roughly 12-30 base FPS before frame generation; higher tiers primarily buy resolution, Series X detail, and frame generation.'
  );

  if (hw.commitFreeMb > 0 && hw.commitFreeMb < COMMIT_TIGHT_MB) {
    notes.push(
      `Only ${formatGb(hw.commitFreeMb)} commit free: per-start launcher caps DARNER_PIPELINE_WORKERS=2.`
    );
  } else if (hw.commitFreeMb > 0 && hw.commitFreeMb < COMMIT_COMFORT_MB) {
    notes.push(
      `${formatGb(hw.commitFreeMb)} commit free (under 32 GB comfort threshold): per-start launcher caps DARNER_PIPELINE_WORKERS=4.`
    );
  }

  const isSeriesX = rows.some(([k, v]) => k === 'DARNER_MENU_CONSOLE' && v === 'series-x');
  if (isSeriesX && hw.ramMb > 0 && hw.ramMb <= RAM_32_GB_MB) {
    notes.push(
      `Series X on ${formatGb(hw.ramMb)} RAM: 32 GB PCs needed a 40-80 GB Windows page file to avoid OOM at higher resolutions.`
    );
  }

  const matchesBase =
    rows.length === baseRows.length &&
    rows.every(([k, v], i) => baseRows[i][0] === k && baseRows[i][1] === v);

  const preset: PresetId = matchesBase ? base : 'custom';
  if (preset === 'custom') {
    reasons.push(`PRESETS shows CUSTOM because individual ${base.toUpperCase()} rows were adjusted above.`);
  }

  const settings: Array<[string, string]> = [[PRESET_KEY, preset], ...rows, ...extra];
  const perStart = computePerStartSwitches(hw, framegenX);

  return {
    tier,
    budgetTier,
    budgetMb,
    budgetKnown,
    rtxSeries: rtx ? rtx.series : null,
    isWorkstation: rtx ? rtx.workstation : false,
    isLaptop: laptop,
    base,
    preset,
    settings,
    reasons,
    notes,
    uploadHeaps,
    perStart,
  };
}
