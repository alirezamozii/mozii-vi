export type SettingsPageId =
  | 'picture'
  | 'lighting'
  | 'memory'
  | 'framegen'
  | 'display'
  | 'stats'
  | 'controls'
  | 'tools'
  | 'advanced';

export type PresetId =
  | 'custom'
  | 'ultra'
  | 'low'
  | 'medium'
  | 'high'
  | 'veryhigh'
  | 'max';

export interface SettingOption {
  value: string;
  label: string;
  labelZh?: string;
}

export interface SettingRow {
  key: string;
  label: string;
  labelZh: string;
  page: SettingsPageId;
  values: SettingOption[];
  live: boolean;
  inPresets: boolean;
  saved: boolean;
  description: string;
  performance: string;
  consoleFilter?: 'series-x' | 'series-s';
}

export interface SettingPageMeta {
  id: SettingsPageId;
  label: string;
  labelZh: string;
  summary: string;
}

export const PRESET_KEY = 'DARNER_MENU_PRESET';

export const SETTING_PAGES: SettingPageMeta[] = [
  {
    id: 'picture',
    label: 'Picture',
    labelZh: '画面',
    summary: 'Console profile, render resolution, DLSS/FSR4 upscaling, ray tracing, Reflex, sharpening, and frame cap.',
  },
  {
    id: 'lighting',
    label: 'Lighting',
    labelZh: '光照',
    summary: 'Ambient light estimation, shadow lift, neutral probe light, reflection stand-in, fog cap, and water/face passes.',
  },
  {
    id: 'memory',
    label: 'Memory',
    labelZh: '显存与内存',
    summary: 'VRAM limit, texture quality, soft views for cutscene freezes, non-blocking textures, and copy-back rules.',
  },
  {
    id: 'framegen',
    label: 'Frame Generation',
    labelZh: '帧生成',
    summary: 'DLSS 2x-6x frame generation, AMD FSR 3/4 selection, movie gate, and third-party RTX 20/30 unlocker options.',
  },
  {
    id: 'display',
    label: 'Display & Info',
    labelZh: '显示与信息',
    summary: 'FPS bottleneck advisor (F2), top FPS line, HUD corner, borderless fullscreen, HDR, language, and intro skip.',
  },
  {
    id: 'stats',
    label: 'Stats Panel',
    labelZh: '统计面板',
    summary: 'Live F3 telemetry panel transparency, GPU/CPU/memory rows, hardware specs, and two-minute graphs.',
  },
  {
    id: 'controls',
    label: 'Controls',
    labelZh: '控制',
    summary: 'Input mode (Auto/Keyboard/Gamepad/DualSense), mouse capture, bindings.ini toggle, vehicle camera, and IME lock.',
  },
  {
    id: 'tools',
    label: 'Tools',
    labelZh: '工具',
    summary: 'Shader precompilation worker count and storage folder overrides.',
  },
  {
    id: 'advanced',
    label: 'Advanced',
    labelZh: '高级（测试用）',
    summary: 'Low-level D3D12.X translation switches. Defaults are tested fastest on most PCs; change one at a time.',
  },
];

export const PRESETS: Record<Exclude<PresetId, 'custom'>, ReadonlyArray<[string, string]>> = {
  ultra: [
    ['DARNER_MENU_CONSOLE', 'series-s'],
    ['DARNER_MENU_S_RES', '540'],
    ['DARNER_MENU_RES', '1080to1440'],
    ['DARNER_MENU_DLSS', 'performance'],
    ['DARNER_MENU_RT', 'off'],
    ['DARNER_AMBIENT', ''],
    ['DARNER_AMBIENT_SPECULAR', ''],
    ['DARNER_AMBIENT_AIR', ''],
    ['DARNER_PAINTED_EVERY', ''],
    ['DARNER_TEXTURE_QUALITY', 'low'],
  ],
  low: [
    ['DARNER_MENU_CONSOLE', 'series-s'],
    ['DARNER_MENU_S_RES', '540'],
    ['DARNER_MENU_RES', '1080to1440'],
    ['DARNER_MENU_DLSS', 'performance'],
    ['DARNER_MENU_RT', 'off'],
    ['DARNER_AMBIENT', '0.8'],
    ['DARNER_AMBIENT_SPECULAR', '1'],
    ['DARNER_AMBIENT_AIR', '1'],
    ['DARNER_PAINTED_EVERY', ''],
    ['DARNER_TEXTURE_QUALITY', 'half'],
  ],
  medium: [
    ['DARNER_MENU_CONSOLE', 'series-s'],
    ['DARNER_MENU_S_RES', '720'],
    ['DARNER_MENU_RES', '1080to1440'],
    ['DARNER_MENU_DLSS', 'quality'],
    ['DARNER_MENU_RT', 'off'],
    ['DARNER_AMBIENT', '0.8'],
    ['DARNER_AMBIENT_SPECULAR', '1'],
    ['DARNER_AMBIENT_AIR', '1'],
    ['DARNER_PAINTED_EVERY', ''],
    ['DARNER_TEXTURE_QUALITY', 'half'],
  ],
  high: [
    ['DARNER_MENU_CONSOLE', 'series-x'],
    ['DARNER_MENU_RES', '1080to1440'],
    ['DARNER_MENU_S_RES', '720'],
    ['DARNER_MENU_DLSS', 'quality'],
    ['DARNER_MENU_RT', 'off'],
    ['DARNER_AMBIENT', '0.8'],
    ['DARNER_AMBIENT_SPECULAR', '1'],
    ['DARNER_AMBIENT_AIR', '1'],
    ['DARNER_PAINTED_EVERY', ''],
    ['DARNER_TEXTURE_QUALITY', 'medium'],
  ],
  veryhigh: [
    ['DARNER_MENU_CONSOLE', 'series-x'],
    ['DARNER_MENU_RES', '1440'],
    ['DARNER_MENU_S_RES', '720'],
    ['DARNER_MENU_DLSS', 'dlaa'],
    ['DARNER_MENU_RT', 'software'],
    ['DARNER_AMBIENT', '0.8'],
    ['DARNER_AMBIENT_SPECULAR', '1'],
    ['DARNER_AMBIENT_AIR', '1'],
    ['DARNER_PAINTED_EVERY', ''],
    ['DARNER_TEXTURE_QUALITY', ''],
  ],
  max: [
    ['DARNER_MENU_CONSOLE', 'series-x'],
    ['DARNER_MENU_RES', '4k'],
    ['DARNER_MENU_S_RES', '720'],
    ['DARNER_MENU_DLSS', 'dlaa'],
    ['DARNER_MENU_RT', 'hardware'],
    ['DARNER_AMBIENT', '0.8'],
    ['DARNER_AMBIENT_SPECULAR', '1'],
    ['DARNER_AMBIENT_AIR', '1'],
    ['DARNER_PAINTED_EVERY', '4'],
    ['DARNER_TEXTURE_QUALITY', ''],
  ],
};

export const PRESET_OPTIONS: SettingOption[] = [
  { value: 'custom', label: 'Custom', labelZh: '自定义' },
  { value: 'ultra', label: 'Ultra Performance', labelZh: '极致性能' },
  { value: 'low', label: 'Low', labelZh: '低' },
  { value: 'medium', label: 'Medium', labelZh: '中' },
  { value: 'high', label: 'High', labelZh: '高' },
  { value: 'veryhigh', label: 'Very High', labelZh: '极高' },
  { value: 'max', label: 'Max (Highest Quality)', labelZh: '最高画质' },
];

const UNSET_ON: SettingOption[] = [
  { value: '', label: 'Off', labelZh: '关' },
  { value: '1', label: 'On', labelZh: '开' },
];

const ON_UNSET: SettingOption[] = [
  { value: '1', label: 'On', labelZh: '开' },
  { value: '', label: 'Off', labelZh: '关' },
];

const SHOWN_HIDDEN: SettingOption[] = [
  { value: '1', label: 'Shown', labelZh: '显示' },
  { value: '0', label: 'Hidden', labelZh: '隐藏' },
];

const STAGES: SettingOption[] = [
  { value: '2', label: '2 (Fastest)', labelZh: '2（最快）' },
  { value: '1', label: '1', labelZh: '1' },
  { value: '0', label: '0 (Off)', labelZh: '0（关）' },
];

export const PRESET_CONTROLLED_KEYS = new Set<string>(
  PRESETS.max.map(([k]) => k)
);

export const SETTING_ROWS: SettingRow[] = [
  // PICTURE
  {
    key: 'DARNER_MENU_CONSOLE',
    label: 'Console Profile',
    labelZh: '主机模式',
    page: 'picture',
    values: [
      { value: 'series-x', label: 'Series X', labelZh: 'Series X' },
      { value: 'series-s', label: 'Series S (Faster)', labelZh: 'Series S（更快）' },
    ],
    live: false,
    inPresets: true,
    saved: true,
    description: 'Which Xbox profile the title runs as. Series X increases detail, view distance, and textures; Series S cuts GPU, CPU, RAM, and VRAM use.',
    performance: 'Series S is much lighter on 8 GB GPUs and slower CPUs.',
  },
  {
    key: 'DARNER_MENU_RES',
    label: 'Resolution (Series X)',
    labelZh: '分辨率（Series X）',
    page: 'picture',
    consoleFilter: 'series-x',
    values: [
      { value: '1440', label: '2560x1440' },
      { value: '1080to1440', label: '1920x1080 to 2560x1440' },
      { value: '4k', label: '3840x2160 (4K)' },
    ],
    live: false,
    inPresets: true,
    saved: true,
    description: 'Internal render and output size for Series X. 1080to1440 renders at 1080p and upscales to 1440p.',
    performance: '1440p draws ~1.8x pixels of 1080p; 4K draws 2.25x pixels of 1440p and uses significantly more VRAM.',
  },
  {
    key: 'DARNER_MENU_S_RES',
    label: 'Scene Resolution (Series S)',
    labelZh: '场景分辨率（Series S）',
    page: 'picture',
    consoleFilter: 'series-s',
    values: [
      { value: '720', label: '1280x720 (The Game)' },
      { value: '626', label: '1113x626' },
      { value: '540', label: '960x540' },
      { value: '360', label: '640x360 (Arms Flicker)' },
    ],
    live: false,
    inPresets: true,
    saved: true,
    description: 'Internal scene size for Series S. Sizes other than 1280x720 require DLSS enabled.',
    performance: 'Smaller is faster. Avoid 640x360 unless VRAM is under 5.5 GB (arms may flicker).',
  },
  {
    key: 'DARNER_MENU_S_OUT',
    label: 'Output Size (Series S)',
    labelZh: '输出分辨率（Series S）',
    page: 'picture',
    consoleFilter: 'series-s',
    values: [
      { value: '', label: '1920x1080 (Default)' },
      { value: '1440', label: '2560x1440' },
      { value: '4k', label: '3840x2160 (4K)' },
    ],
    live: false,
    inPresets: false,
    saved: true,
    description: 'Series S output resolution above 1080p. Requires DLSS; 4K peaked at 5.6 GB VRAM in testing.',
    performance: 'Higher output increases GPU upscaling cost and VRAM footprint.',
  },
  {
    key: 'DARNER_MENU_DLSS',
    label: 'DLSS / FSR 4',
    labelZh: 'DLSS / FSR 4 超分',
    page: 'picture',
    values: [
      { value: 'quality', label: 'Quality', labelZh: '质量' },
      { value: 'balanced', label: 'Balanced', labelZh: '平衡' },
      { value: 'performance', label: 'Performance', labelZh: '性能' },
      { value: 'ultraperformance', label: 'Ultra Performance', labelZh: '极致性能' },
      { value: 'dlaa', label: 'DLAA (Native)', labelZh: 'DLAA（原生）' },
      { value: 'off', label: 'Off', labelZh: '关' },
    ],
    live: false,
    inPresets: true,
    saved: true,
    description: 'NVIDIA DLSS upscaling (or AMD FSR 4 scale when FSR 4 is selected). DLAA is native anti-aliasing and falls back to Quality on Series S.',
    performance: 'Ultra Performance is fastest; DLAA is sharpest and heaviest on GPU.',
  },
  {
    key: 'DARNER_DLSS_PRESET',
    label: 'DLSS Model',
    labelZh: 'DLSS 模型',
    page: 'picture',
    values: [
      { value: '', label: 'Default' },
      { value: 'auto', label: 'Auto (By Mode)' },
      { value: 'k', label: 'K' },
      { value: 'j', label: 'J' },
      { value: 'm', label: 'M' },
      { value: 'l', label: 'L' },
    ],
    live: false,
    inPresets: false,
    saved: true,
    description: 'AUTO picks M for Performance, L for Ultra Performance, and K for the rest.',
    performance: 'Newer transformer models (K, M, L) cost slightly more GPU time.',
  },
  {
    key: 'DARNER_MENU_RT',
    label: 'Ray Tracing',
    labelZh: '光线追踪',
    page: 'picture',
    values: [
      { value: 'off', label: 'Off', labelZh: '关' },
      { value: 'software', label: 'Software', labelZh: '软件光追' },
      { value: 'hardware', label: 'Hardware (Trial)', labelZh: '硬件光追（试验）' },
    ],
    live: false,
    inPresets: true,
    saved: true,
    description: 'Ray-traced lighting, shadows, and reflections. With Off, Light Estimate stands in for them.',
    performance: 'Heavy GPU and VRAM cost (>10 GB at Max); Off is fastest and most stable.',
  },
  {
    key: 'DARNER_REFLEX',
    label: 'NVIDIA Reflex',
    labelZh: 'NVIDIA Reflex 低延迟',
    page: 'picture',
    values: [
      { value: '', label: 'Off', labelZh: '关' },
      { value: 'on', label: 'On', labelZh: '开' },
      { value: 'boost', label: 'On + Boost', labelZh: '开 + 增强' },
    ],
    live: false,
    inPresets: false,
    saved: true,
    description: 'Cuts render queue delay and bypasses artificial present pacing (requires Streamline files).',
    performance: 'Lower input latency; Boost keeps GPU clocks higher.',
  },
  {
    key: 'DARNER_MENU_FPS',
    label: 'Frame Rate Cap',
    labelZh: '帧率上限',
    page: 'picture',
    values: [
      { value: '1000', label: 'None', labelZh: '无限制' },
      { value: '120', label: '120 FPS' },
      { value: '60', label: '60 FPS' },
      { value: '30', label: '30 FPS (Console)' },
    ],
    live: false,
    inPresets: false,
    saved: true,
    description: 'Maximum presented frames per second. 30 is the console target rate.',
    performance: 'A reachable cap steadies frame pacing and reduces heat.',
  },
  {
    key: 'DARNER_SHARPEN',
    label: 'DLSS Sharpen Amount',
    labelZh: 'DLSS 锐化强度',
    page: 'picture',
    values: [
      { value: '0', label: 'Off' },
      { value: '0.25', label: '0.25' },
      { value: '0.5', label: '0.50' },
      { value: '0.75', label: '0.75' },
      { value: '1', label: '1.00' },
      { value: '1.5', label: '1.50' },
      { value: '2', label: '2.00 (Max)' },
    ],
    live: true,
    inPresets: false,
    saved: true,
    description: 'Post-upscale sharpening strength when DLSS is active.',
    performance: 'Negligible GPU cost; applies live.',
  },
  {
    key: 'DARNER_SHARPENER',
    label: 'Sharpener Algorithm',
    labelZh: '锐化算法',
    page: 'picture',
    values: [
      { value: '', label: 'NIS' },
      { value: 'cas', label: 'CAS' },
    ],
    live: true,
    inPresets: false,
    saved: true,
    description: 'Chooses between NVIDIA Image Scaling (NIS) and AMD Contrast Adaptive Sharpening (CAS).',
    performance: 'Negligible GPU cost; applies live.',
  },
  {
    key: 'DARNER_MIP_BIAS',
    label: 'Texture LOD Bias',
    labelZh: '纹理 LOD 偏移',
    page: 'picture',
    values: [
      { value: '', label: 'Off' },
      { value: 'auto', label: 'Auto (DLSS)' },
      { value: 'auto-soft', label: 'Auto Soft' },
      { value: '-1', label: '-1.00' },
      { value: '-0.5', label: '-0.50' },
      { value: '0', label: '0.00' },
      { value: '0.5', label: '+0.50' },
    ],
    live: true,
    inPresets: false,
    saved: true,
    description: 'Adjusts sampler mip-map bias for sharper distant textures with DLSS.',
    performance: 'Negligible; very negative values can shimmer.',
  },

  // LIGHTING
  {
    key: 'DARNER_AMBIENT',
    label: 'Light Estimate',
    labelZh: '环境光照估算',
    page: 'lighting',
    values: [
      { value: '0.8', label: '0.8 (Default)' },
      { value: '1', label: '1.0' },
      { value: '0.5', label: '0.5' },
      { value: '', label: 'Off', labelZh: '关' },
    ],
    live: false,
    inPresets: true,
    saved: true,
    description: 'Stand-in ambient light for shaded and indoor areas when ray tracing is Off.',
    performance: 'Very small GPU cost.',
  },
  {
    key: 'DARNER_SHADOW_LIFT',
    label: 'Gray Shadow Lift',
    labelZh: '暗部提亮',
    page: 'lighting',
    values: [
      { value: '0', label: '0% (Off)' },
      { value: '0.03', label: '10%' },
      { value: '0.06', label: '20%' },
      { value: '0.09', label: '30%' },
      { value: '0.12', label: '40%' },
      { value: '0.15', label: '50%' },
      { value: '0.18', label: '60%' },
      { value: '0.24', label: '80%' },
      { value: '0.3', label: '100% (Max)' },
    ],
    live: true,
    inPresets: false,
    saved: true,
    description: 'Brightens the darkest pixels before HUD draw for overly dark scenes.',
    performance: 'None; applies live.',
  },
  {
    key: 'DARNER_PROBE_NEUTRAL',
    label: 'Neutral Probe Light',
    labelZh: '中性探针光照',
    page: 'lighting',
    values: [
      { value: '0.3', label: 'On', labelZh: '开' },
      { value: '0', label: 'Off', labelZh: '关' },
    ],
    live: false,
    inPresets: false,
    saved: true,
    description: 'Uses neutral gray instead of colored tint where the light estimate finds no light.',
    performance: 'None.',
  },
  {
    key: 'DARNER_AMBIENT_SPECULAR',
    label: 'Reflection Estimate',
    labelZh: '反射估算',
    page: 'lighting',
    values: ON_UNSET,
    live: false,
    inPresets: true,
    saved: true,
    description: 'Stand-in specular reflections when ray tracing is off. Turn off if reflections show odd tints.',
    performance: 'Very small GPU cost.',
  },
  {
    key: 'DARNER_AMBIENT_AIR',
    label: 'Fog Cap',
    labelZh: '雾效亮度上限',
    page: 'lighting',
    values: [
      { value: '0.5', label: '0.5' },
      { value: '0.6', label: '0.6' },
      { value: '0.75', label: '0.75' },
      { value: '1', label: '1.0' },
      { value: '1.5', label: '1.5' },
      { value: '2', label: '2.0' },
      { value: '', label: 'None', labelZh: '无上限' },
    ],
    live: false,
    inPresets: true,
    saved: true,
    description: 'Caps maximum atmospheric fog brightness to prevent glowing haze.',
    performance: 'None.',
  },
  {
    key: 'DARNER_WATER_LIGHT',
    label: 'Water Light',
    labelZh: '水体深度光照',
    page: 'lighting',
    values: UNSET_ON,
    live: false,
    inPresets: false,
    saved: true,
    description: 'Depth-based water lighting pass. Off by default on 32-lane hosts to avoid underwater dark blocks.',
    performance: 'Off is slightly faster.',
  },
  {
    key: 'DARNER_LEAVE_OUT',
    label: 'Face Relocation & Heat Haze',
    labelZh: '面部定位与热浪扭曲',
    page: 'lighting',
    values: [
      { value: '02384a60fda6f2d0,731a39171b568298', label: 'Left Out (Default)' },
      { value: '', label: 'Run (Slower, Smears)' },
    ],
    live: false,
    inPresets: false,
    saved: true,
    description: 'Skips two passes that caused smearing on some cards.',
    performance: 'Left Out is faster.',
  },
  {
    key: 'DARNER_PAINTED_EVERY',
    label: 'Repainted Textures',
    labelZh: '动态重绘纹理检查',
    page: 'lighting',
    values: [
      { value: '', label: 'Off', labelZh: '关' },
      { value: '1', label: 'Every Frame', labelZh: '每帧' },
      { value: '4', label: 'Every 4 Frames', labelZh: '每 4 帧' },
    ],
    live: false,
    inPresets: true,
    saved: true,
    description: 'Checks for screens or dynamic signs redrawn by the title without explicit barriers.',
    performance: 'Costs CPU time; Every Frame is heaviest.',
  },

  // MEMORY
  {
    key: 'DARNER_VRAM_BUDGET_MB',
    label: 'Video Memory Limit',
    labelZh: '显存上限',
    page: 'memory',
    values: [
      { value: '', label: 'Auto (Windows Budget)' },
      { value: '4096', label: '4 GB' },
      { value: '6144', label: '6 GB' },
      { value: '8192', label: '8 GB' },
      { value: '10240', label: '10 GB' },
      { value: '12288', label: '12 GB' },
    ],
    live: false,
    inPresets: false,
    saved: true,
    description: 'Target local VRAM limit. Set slightly below your card size to avoid OOM crashes with background apps.',
    performance: 'Prevents paging stalls on 8 GB cards.',
  },
  {
    key: 'DARNER_TEXTURE_QUALITY',
    label: 'Texture Quality',
    labelZh: '纹理质量',
    page: 'memory',
    values: [
      { value: '', label: 'Full (Default)' },
      { value: 'high', label: 'High' },
      { value: 'medium', label: 'Medium' },
      { value: 'half', label: 'Half' },
      { value: 'low', label: 'Low' },
    ],
    live: false,
    inPresets: true,
    saved: true,
    description: 'Drops top mip levels on large textures to save VRAM.',
    performance: 'Major VRAM savings on 6-12 GB cards.',
  },
  {
    key: 'DARNER_SOFT_VIEWS',
    label: 'Soft Views (No Cut Freezes)',
    labelZh: '软视图（避免过场卡死）',
    page: 'memory',
    values: [
      { value: 'copies', label: 'On', labelZh: '开' },
      { value: '', label: 'Off', labelZh: '关' },
    ],
    live: false,
    inPresets: false,
    saved: true,
    description: 'Keeps dual-mapped memory as copies instead of Windows views, avoiding cutscene freezes.',
    performance: 'Prevents freezes at a modest RAM cost.',
  },
  {
    key: 'DARNER_TEXTURE_NO_WAIT',
    label: 'Texture No Wait',
    labelZh: '纹理不等待加载',
    page: 'memory',
    values: ON_UNSET,
    live: false,
    inPresets: false,
    saved: true,
    description: 'Displays partially uploaded textures immediately instead of stalling the frame.',
    performance: 'Fewer frame stalls.',
  },
  {
    key: 'DARNER_WC_NO_BACK',
    label: 'Skip Big Copy-Backs',
    labelZh: '跳过大缓冲区回传',
    page: 'memory',
    values: ON_UNSET,
    live: false,
    inPresets: false,
    saved: true,
    description: 'Keeps shader writes to large buffers on the GPU instead of copying back to system RAM every frame.',
    performance: 'Faster; turn Off only for visual debugging.',
  },
  {
    key: 'DARNER_INPLACE_VIEW',
    label: 'Card Reads Game Memory',
    labelZh: '显卡直读游戏内存',
    page: 'memory',
    values: [
      { value: '', label: 'Off (Default)' },
      { value: '1', label: 'Mode 1' },
      { value: '2', label: 'Mode 2' },
    ],
    live: false,
    inPresets: false,
    saved: true,
    description: 'Lets the GPU read select game memory in place instead of staging copies.',
    performance: 'Experimental memory optimization.',
  },

  // FRAME GENERATION
  {
    key: 'DARNER_MENU_FRAMEGEN',
    label: 'Frame Generation',
    labelZh: '帧生成倍数',
    page: 'framegen',
    values: [
      { value: '0', label: 'Off', labelZh: '关' },
      { value: '2', label: '2X' },
      { value: '3', label: '3X' },
      { value: '4', label: '4X' },
      { value: '5', label: '5X' },
      { value: '6', label: '6X (Most)' },
    ],
    live: false,
    inPresets: false,
    saved: true,
    description: '2X needs RTX 40+ (or FSR 3 / mod on RTX 20/30). 3X-6X Multi Frame Generation requires RTX 50.',
    performance: 'Raises displayed FPS; adds slight latency and ~2.3 GB VRAM overhead.',
  },
  {
    key: 'DARNER_MENU_FG_TYPE',
    label: 'Frame Gen Type',
    labelZh: '帧生成类型',
    page: 'framegen',
    values: [
      { value: 'auto', label: 'Auto', labelZh: '自动' },
      { value: 'dlss', label: 'DLSS' },
      { value: 'fsr', label: 'FSR 3 (Older Cards)' },
      { value: 'fsr4', label: 'FSR 4.0.2 (Experimental)' },
    ],
    live: false,
    inPresets: false,
    saved: true,
    description: 'AUTO uses DLSS FG on RTX 40+ and AMD FSR 3 (2X max) on older cards. FSR 3 requires DLSS upscaling on.',
    performance: 'DLSS FG has smoother pacing; FSR 3 enables 2X on RTX 20/30.',
  },
  {
    key: 'DARNER_MOVIE_GATE',
    label: 'Pause Frame Gen in Movies',
    labelZh: '视频播放时暂停帧生成',
    page: 'framegen',
    values: UNSET_ON,
    live: false,
    inPresets: false,
    saved: true,
    description: 'Leave Off unless videos glitch; in the open world the title touches video decoders nearly every frame.',
    performance: 'Turning On may disable FG during gameplay.',
  },
  {
    key: 'DARNER_MFG_UNLOCKER',
    label: 'MFG Unlocker (Mod, RTX 20/30)',
    labelZh: 'MFG Unlocker 模组（RTX 20/30）',
    page: 'framegen',
    values: UNSET_ON,
    live: false,
    inPresets: false,
    saved: true,
    description: 'Third-party mod unlocking DLSS frame generation on RTX 20/30 cards. Requires DLSS on and Frame Gen >= 2X.',
    performance: 'Unsupported by NVIDIA; turn Off if crashes occur.',
  },
  {
    key: 'DARNER_FORCE_MFG_RTX40',
    label: 'Force 3X on RTX 40 (Mod)',
    labelZh: 'RTX 40 强制 3X（模组）',
    page: 'framegen',
    values: UNSET_ON,
    live: false,
    inPresets: false,
    saved: true,
    description: 'Enables 3X DLSS FG on RTX 40 cards via MFG Unlocker (no hardware flip metering, less even pacing).',
    performance: 'Higher displayed FPS with rougher frame pacing.',
  },

  // DISPLAY AND INFO
  {
    key: 'DARNER_ADVISOR',
    label: 'What Limits FPS (F2)',
    labelZh: '帧率瓶颈提示（F2）',
    page: 'display',
    values: [
      { value: '0', label: 'Off', labelZh: '关' },
      { value: '1', label: 'On', labelZh: '开' },
    ],
    live: true,
    inPresets: false,
    saved: true,
    description: 'Shows whether GPU, CPU, VRAM, or shader compilation limits frame rate and suggests concrete fixes.',
    performance: 'Negligible; applies live.',
  },
  {
    key: 'DARNER_FPS_LINE',
    label: 'FPS at Top',
    labelZh: '顶部帧率条',
    page: 'display',
    values: [
      { value: '1', label: 'On', labelZh: '开' },
      { value: '0', label: 'Off', labelZh: '关' },
    ],
    live: true,
    inPresets: false,
    saved: true,
    description: 'Compact FPS and frame-time readout.',
    performance: 'Negligible; applies live.',
  },
  {
    key: 'DARNER_HUD_SIDE',
    label: 'HUD Corner',
    labelZh: 'HUD 位置',
    page: 'display',
    values: [
      { value: 'left', label: 'Top Left' },
      { value: 'right', label: 'Top Right' },
      { value: 'bottom-left', label: 'Bottom Left' },
      { value: 'bottom-right', label: 'Bottom Right' },
    ],
    live: true,
    inPresets: false,
    saved: true,
    description: 'Corner placement for the FPS line and F3 stats panel.',
    performance: 'None; applies live.',
  },
  {
    key: 'DARNER_FULLSCREEN',
    label: 'Fullscreen (Borderless)',
    labelZh: '无边框全屏',
    page: 'display',
    values: UNSET_ON,
    live: false,
    inPresets: false,
    saved: true,
    description: 'Launches the game window in borderless fullscreen.',
    performance: 'No real difference.',
  },
  {
    key: 'DARNER_HDR',
    label: 'HDR Output',
    labelZh: 'HDR 输出',
    page: 'display',
    values: UNSET_ON,
    live: false,
    inPresets: false,
    saved: true,
    description: 'Enables HDR swapchain when Windows HDR is active on the display.',
    performance: 'Negligible.',
  },
  {
    key: 'DARNER_MENU_LANGUAGE',
    label: 'Interface Language',
    labelZh: '界面语言',
    page: 'display',
    values: [
      { value: 'auto', label: 'System Language' },
      { value: 'en', label: 'English' },
      { value: 'zh-CN', label: '简体中文' },
    ],
    live: false,
    inPresets: false,
    saved: true,
    description: 'Language used by F1 menu, HUD advisor, and CLI launchers.',
    performance: 'None.',
  },
  {
    key: 'DARNER_SKIP_BINK',
    label: 'Skip Intro Videos',
    labelZh: '跳过开场视频',
    page: 'display',
    values: UNSET_ON,
    live: false,
    inPresets: false,
    saved: true,
    description: 'Skips startup logos and intro Bink movies (in-game cutscenes still play).',
    performance: 'Faster startup.',
  },

  // STATS PANEL
  {
    key: 'DARNER_PANEL',
    label: 'Stats Panel (F3)',
    labelZh: '统计面板（F3）',
    page: 'stats',
    values: [
      { value: '0', label: 'Off', labelZh: '关' },
      { value: '1', label: 'On', labelZh: '开' },
    ],
    live: true,
    inPresets: false,
    saved: true,
    description: 'Shows the full telemetry overlay in the selected HUD corner.',
    performance: 'Very small; applies live.',
  },
  {
    key: 'DARNER_PANEL_SEE',
    label: 'Panel Transparency',
    labelZh: '面板透明度',
    page: 'stats',
    values: [
      { value: '', label: 'Off (Solid)' },
      { value: '25', label: '25%' },
      { value: '50', label: '50%' },
      { value: '75', label: '75%' },
      { value: '100', label: '100%' },
    ],
    live: true,
    inPresets: false,
    saved: true,
    description: 'Background translucency of the F3 panel while keeping text solid.',
    performance: 'None; applies live.',
  },
  {
    key: 'DARNER_PANEL_FPS',
    label: 'FPS & Frame Time',
    labelZh: '帧率与帧时间',
    page: 'stats',
    values: SHOWN_HIDDEN,
    live: true,
    inPresets: false,
    saved: true,
    description: 'Displays FPS, frame time, and worst recent frame spike.',
    performance: 'None.',
  },
  {
    key: 'DARNER_PANEL_GPU',
    label: 'GPU Time & Draws',
    labelZh: 'GPU 耗时与绘制数',
    page: 'stats',
    values: SHOWN_HIDDEN,
    live: true,
    inPresets: false,
    saved: true,
    description: 'GPU execution time, GPU wait time, draws per frame, and skipped draws.',
    performance: 'None.',
  },
  {
    key: 'DARNER_PANEL_MEMORY',
    label: 'Game RAM & VRAM',
    labelZh: '游戏内存与显存',
    page: 'stats',
    values: SHOWN_HIDDEN,
    live: true,
    inPresets: false,
    saved: true,
    description: 'Local GPU memory against Windows budget, shared GPU memory, and game RAM.',
    performance: 'None.',
  },
  {
    key: 'DARNER_PANEL_GRAPHS',
    label: '2-Minute Graphs',
    labelZh: '两分钟走势图',
    page: 'stats',
    values: SHOWN_HIDDEN,
    live: true,
    inPresets: false,
    saved: true,
    description: 'Rolling graphs for FPS, CPU usage, RAM, and VRAM.',
    performance: 'Negligible.',
  },

  // CONTROLS
  {
    key: 'DARNER_CONTROLS',
    label: 'Controls Mode',
    labelZh: '控制方式',
    page: 'controls',
    values: [
      { value: '', label: 'Auto' },
      { value: 'keyboard', label: 'Keyboard' },
      { value: 'gamepad', label: 'Gamepad' },
      { value: 'dualsense', label: 'DualSense (Native)' },
    ],
    live: false,
    inPresets: false,
    saved: true,
    description: 'Selects input path and prompt icons. DualSense reads Sony controllers directly over USB/Bluetooth.',
    performance: 'None.',
  },
  {
    key: 'DARNER_MOUSE_CAPTURE',
    label: 'Mouse Capture',
    labelZh: '鼠标捕获',
    page: 'controls',
    values: UNSET_ON,
    live: false,
    inPresets: false,
    saved: true,
    description: 'Locks and hides the cursor inside the game window during play (toggle live with F9).',
    performance: 'None.',
  },
  {
    key: 'DARNER_MNK',
    label: 'Mouse and Keyboard (bindings.ini)',
    labelZh: '键鼠映射模式',
    page: 'controls',
    values: UNSET_ON,
    live: false,
    inPresets: false,
    saved: true,
    description: 'Enables keyboard/mouse pad emulation using bindings.ini (disables physical gamepad reading).',
    performance: 'None.',
  },
  {
    key: 'DARNER_VEHICLE_AUTO_CENTER',
    label: 'Vehicle Auto-Center',
    labelZh: '载具视角自动回中',
    page: 'controls',
    values: UNSET_ON,
    live: true,
    inPresets: false,
    saved: true,
    description: 'Off bypasses automatic vehicle camera re-centering (toggle live with F8).',
    performance: 'None; applies live.',
  },
  {
    key: 'DARNER_IME_ENGLISH',
    label: 'English Keyboard Layout',
    labelZh: '锁定英文输入法',
    page: 'controls',
    values: UNSET_ON,
    live: false,
    inPresets: false,
    saved: true,
    description: 'Forces English IME in the game window so CJK/dead-key IMEs do not intercept gameplay keys.',
    performance: 'None.',
  },

  // TOOLS
  {
    key: 'DARNER_PRELOAD_JOBS',
    label: 'Precompile Workers',
    labelZh: '预编译线程数',
    page: 'tools',
    values: [
      { value: '0', label: 'Auto (All Cores / 2/3 Pipelines)' },
      { value: '2', label: '2 Workers' },
      { value: '4', label: '4 Workers' },
      { value: '6', label: '6 Workers' },
      { value: '8', label: '8 Workers' },
      { value: '12', label: '12 Workers' },
      { value: '16', label: '16 Workers' },
    ],
    live: false,
    inPresets: false,
    saved: true,
    description: 'Worker count for shader translation and pipeline warming during darner preload.',
    performance: 'Lower values keep Windows responsive during preload.',
  },

  // ADVANCED
  {
    key: 'DARNER_EARLY_DEPTH',
    label: 'Early Depth Test',
    labelZh: '早期深度测试',
    page: 'advanced',
    values: ON_UNSET,
    live: false,
    inPresets: false,
    saved: true,
    description: 'Drops occluded pixels before shading, matching console behavior.',
    performance: 'On is faster.',
  },
  {
    key: 'DARNER_RELAY',
    label: 'Relay (Speed, Triangles)',
    labelZh: '命令中继阶段',
    page: 'advanced',
    values: STAGES,
    live: false,
    inPresets: false,
    saved: true,
    description: 'Submits drawing work from a dedicated relay thread. Lower if triangles corrupt.',
    performance: 'Stage 2 uses the least CPU time.',
  },
  {
    key: 'DARNER_CARD_STEPS',
    label: 'Card Steps',
    labelZh: '显卡侧步骤',
    page: 'advanced',
    values: STAGES,
    live: false,
    inPresets: false,
    saved: true,
    description: 'Moves CPU-GPU sync steps onto the GPU queue in order.',
    performance: 'Stage 2 reduces CPU stalls.',
  },
  {
    key: 'DARNER_INDIRECT_BATCH',
    label: 'Indirect Batch',
    labelZh: '间接绘制合批',
    page: 'advanced',
    values: STAGES,
    live: false,
    inPresets: false,
    saved: true,
    description: 'Batches GPU-driven indirect draws. Lower if geometry goes missing.',
    performance: 'Stage 2 reduces CPU overhead.',
  },
  {
    key: 'DARNER_CARD_BUFFERS_MIN_KB',
    label: 'Card Compares From (KB)',
    labelZh: '显卡比对阈值（KB）',
    page: 'advanced',
    values: [
      { value: '64', label: '64 KB (Default)' },
      { value: '1024', label: '1024 KB' },
    ],
    live: false,
    inPresets: false,
    saved: true,
    description: 'Smallest buffer whose diffs are checked on GPU rather than CPU.',
    performance: '64 KB saves CPU with a small VRAM trade-off.',
  },
  {
    key: 'DARNER_THIN',
    label: 'Thin Lists',
    labelZh: '轻量命令列表',
    page: 'advanced',
    values: ON_UNSET,
    live: false,
    inPresets: false,
    saved: true,
    description: 'Records D3D12.X calls on Darner worker threads. Frame generation requires Thin Lists or Async Submit.',
    performance: 'Usually faster.',
  },
  {
    key: 'DARNER_JOIN_PARTS',
    label: 'Join Parts',
    labelZh: '合并提交段数',
    page: 'advanced',
    values: [
      { value: '8', label: '8 (Default)' },
      { value: '', label: '1 (Off)' },
    ],
    live: false,
    inPresets: false,
    saved: true,
    description: 'Combines consecutive command list segments into fewer submissions.',
    performance: '8 reduces CPU submission cost.',
  },
  {
    key: 'DARNER_ASYNC_SUBMIT',
    label: 'Async Submit',
    labelZh: '异步提交',
    page: 'advanced',
    values: UNSET_ON,
    live: false,
    inPresets: false,
    saved: true,
    description: 'Submits GPU work from a background thread when Thin Lists is Off.',
    performance: 'Only needed when Thin Lists is disabled.',
  },
];

const NON_SAVED_KEYS = new Set([
  'DARNER_MENU_PAGE',
  'DARNER_MENU_HOME',
  'DARNER_MENU_CACHE_DIR',
]);

export function getDefaultSettingsMap(): Record<string, string> {
  const map: Record<string, string> = { [PRESET_KEY]: 'custom' };
  for (const row of SETTING_ROWS) {
    map[row.key] = row.values[0]?.value ?? '';
  }
  return map;
}

export function getRowByKey(key: string): SettingRow | undefined {
  return SETTING_ROWS.find((row) => row.key === key);
}

export function getPresetRows(name: string): ReadonlyArray<[string, string]> | undefined {
  if (name === 'custom') return undefined;
  return PRESETS[name as Exclude<PresetId, 'custom'>];
}

export function detectMatchingPreset(values: Record<string, string>): PresetId {
  for (const [presetName, rows] of Object.entries(PRESETS)) {
    const matchesAll = rows.every(([k, expected]) => (values[k] ?? '') === expected);
    if (matchesAll) {
      return presetName as PresetId;
    }
  }
  return 'custom';
}

export function applyPreset(
  current: Record<string, string>,
  preset: PresetId
): Record<string, string> {
  if (preset === 'custom') {
    return { ...current, [PRESET_KEY]: 'custom' };
  }
  const rows = PRESETS[preset];
  const next: Record<string, string> = { ...current, [PRESET_KEY]: preset };
  for (const [k, v] of rows) {
    next[k] = v;
  }
  return next;
}

export function updateSettingValue(
  current: Record<string, string>,
  key: string,
  value: string
): Record<string, string> {
  const next: Record<string, string> = { ...current, [key]: value };
  if (PRESET_CONTROLLED_KEYS.has(key)) {
    next[PRESET_KEY] = detectMatchingPreset(next);
  }
  return next;
}

/**
 * Exact port of `darner_gpu::settings::parse`:
 * reads `DARNER_*` KEY=VALUE lines in order.
 */
export function parseSettings(text: string): Array<[string, string]> {
  const result: Array<[string, string]> = [];
  for (const rawLine of text.split(/\r?\n/)) {
    const eqIdx = rawLine.indexOf('=');
    if (eqIdx === -1) continue;
    const key = rawLine.slice(0, eqIdx).trim();
    const val = rawLine.slice(eqIdx + 1).trim();
    if (/^DARNER_[A-Z0-9_]+$/.test(key)) {
      result.push([key, val]);
    }
  }
  return result;
}

/**
 * Exact port of `darner_gpu::settings::saved`: last line for key wins.
 */
export function savedValue(
  lines: ReadonlyArray<[string, string]>,
  key: string
): string | undefined {
  for (let i = lines.length - 1; i >= 0; i--) {
    if (lines[i][0] === key) return lines[i][1];
  }
  return undefined;
}

export function settingsMapFromText(text: string): {
  values: Record<string, string>;
  extraLines: Array<[string, string]>;
} {
  const parsed = parseSettings(text);
  const values = getDefaultSettingsMap();
  const knownKeys = new Set([PRESET_KEY, ...SETTING_ROWS.map((r) => r.key)]);
  const extraMap = new Map<string, string>();

  for (const [key, val] of parsed) {
    if (knownKeys.has(key)) {
      values[key] = val;
    } else if (!NON_SAVED_KEYS.has(key)) {
      extraMap.set(key, val);
    }
  }

  return {
    values,
    extraLines: Array.from(extraMap.entries()),
  };
}

/**
 * Exact port of F1 `merged_settings` behavior:
 * preserves comments/unknown lines, replaces changed keys, omits non-saved rows,
 * and omits `DARNER_MENU_*` keys whose value is empty unless explicitly listed.
 */
export function mergeSettings(
  previousText: string,
  changes: ReadonlyArray<[string, string]>
): string {
  const filteredChanges = changes.filter(([k]) => !NON_SAVED_KEYS.has(k));
  const changeMap = new Map<string, string>();
  for (const [k, v] of filteredChanges) {
    changeMap.set(k, v);
  }

  const keptLines: string[] = [];
  if (previousText.trim().length > 0) {
    for (const rawLine of previousText.split(/\r?\n/)) {
      const eqIdx = rawLine.indexOf('=');
      if (eqIdx !== -1) {
        const key = rawLine.slice(0, eqIdx).trim();
        if (changeMap.has(key) || NON_SAVED_KEYS.has(key)) {
          continue;
        }
      }
      if (rawLine.length > 0) {
        keptLines.push(rawLine);
      }
    }
  }

  for (const [key, val] of changeMap.entries()) {
    const row = getRowByKey(key);
    const emptyIsListed = row ? row.values.some((opt) => opt.value === '') : false;
    if (key.startsWith('DARNER_MENU_') && val === '' && !emptyIsListed) {
      continue;
    }
    keptLines.push(`${key}=${val}`);
  }

  return keptLines.join('\n') + (keptLines.length > 0 ? '\n' : '');
}

export function getModifiedEntries(
  values: Record<string, string>
): Array<[string, string]> {
  const defaults = getDefaultSettingsMap();
  const entries: Array<[string, string]> = [];

  if (values[PRESET_KEY] && values[PRESET_KEY] !== 'custom') {
    entries.push([PRESET_KEY, values[PRESET_KEY]]);
  }

  for (const row of SETTING_ROWS) {
    if (!row.saved) continue;
    const currentVal = values[row.key] ?? defaults[row.key];
    if (currentVal !== defaults[row.key]) {
      entries.push([row.key, currentVal]);
    }
  }
  return entries;
}

export function buildSettingsFileText(
  values: Record<string, string>,
  extraLines: ReadonlyArray<[string, string]> = [],
  includeAll = false
): string {
  const defaults = getDefaultSettingsMap();
  const lines: Array<[string, string]> = [];

  if (includeAll || (values[PRESET_KEY] && values[PRESET_KEY] !== 'custom')) {
    lines.push([PRESET_KEY, values[PRESET_KEY] ?? 'custom']);
  }

  for (const row of SETTING_ROWS) {
    if (!row.saved) continue;
    const val = values[row.key] ?? defaults[row.key];
    if (includeAll || val !== defaults[row.key]) {
      lines.push([row.key, val]);
    }
  }

  for (const [k, v] of extraLines) {
    lines.push([k, v]);
  }

  if (lines.length === 0) {
    return '# Darner play defaults active (no overrides saved yet)\n';
  }

  return mergeSettings('', lines);
}
