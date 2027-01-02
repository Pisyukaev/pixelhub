export type AgentState = 'idle' | 'thinking' | 'working' | 'waiting' | 'done' | 'error';

export type BuiltinAgentId = 'claude' | 'antigravity' | 'gemini' | 'cursor' | 'codex' | 'opencode';

export type MascotPackId = 'spark' | 'orbit' | 'crystal' | 'bot' | 'ghost' | 'cat';

export type AssistantDeviceFamily = 'times-gate' | 'astrotoo' | 'pixoo';

export interface AssistantDeviceProfile {
  family: AssistantDeviceFamily;
  screenCount: number;
  canvasSize: number;
  supportsLiveText: boolean;
  supportsAmbientLight: boolean;
}

export type AssistantLayoutMode = 'multi' | 'single';

export interface AssistantSession {
  session_id: string;
  agent: string;
  state: AgentState;
  tool: string | null;
  project: string | null;
  model: string | null;
  context_pct: number | null;
  cost_usd: number | null;
  limit_pct: number | null;
  label: string | null;
  updated_at_ms: number;
  age_secs: number;
}

export interface AssistantStatus {
  listening: boolean;
  port: number;
  error: string | null;
  sessions: AssistantSession[];
}

export interface AssistantIntegrationInfo {
  agent: string;
  detected: boolean;
  installed: boolean;
  statusline_installed: boolean;
  config_path: string;
  note: string | null;
}

export interface AssistantDeviceSettings {
  enabled: boolean;
  /** Times Gate slot indices (0..4) reserved for assistant sessions. */
  screens: number[];
  layoutMode: AssistantLayoutMode;
  animated: boolean;
  showMetrics: boolean;
  showDetails: boolean;
  timeoutSeconds: number;
  ambientAlert: boolean;
}

export interface AssistantMascotConfig {
  /** Agent id (e.g. 'claude', 'gemini') -> built-in mascot pack id. */
  packs: Record<string, MascotPackId>;
  /** Custom stored image filename (`<hash>.<ext>`) per state, applied when no agent override exists. */
  globalSprites: Partial<Record<AgentState, string>>;
  /** Agent id -> state -> stored image filename (`<hash>.<ext>`). */
  agentSprites: Record<string, Partial<Record<AgentState, string>>>;
}

export const AGENT_STATES: readonly AgentState[] = [
  'idle',
  'thinking',
  'working',
  'waiting',
  'done',
  'error',
];

export const BUILTIN_AGENTS: readonly BuiltinAgentId[] = [
  'claude',
  'antigravity',
  'gemini',
  'cursor',
  'codex',
  'opencode',
];

export const MASCOT_PACK_IDS: readonly MascotPackId[] = [
  'spark',
  'orbit',
  'crystal',
  'bot',
  'ghost',
  'cat',
];

export const AGENT_LABELS: Record<string, string> = {
  claude: 'Claude Code',
  antigravity: 'Antigravity',
  gemini: 'Gemini CLI',
  cursor: 'Cursor',
  codex: 'Codex CLI',
  opencode: 'OpenCode',
  custom: 'Custom',
};

export const AGENT_DEFAULT_PACK: Record<string, MascotPackId> = {
  claude: 'spark',
  antigravity: 'orbit',
  gemini: 'crystal',
  codex: 'bot',
  cursor: 'ghost',
  opencode: 'cat',
};
