import { invoke } from '@tauri-apps/api/core';

import type {
  AgentState,
  AssistantIntegrationInfo,
  AssistantStatus,
} from '../types/assistant';

export function getAssistantStatus(timeoutSecs?: number): Promise<AssistantStatus> {
  return invoke<AssistantStatus>('get_assistant_status', {
    timeoutSecs: timeoutSecs ?? null,
  });
}

export function getAssistantIntegrations(): Promise<AssistantIntegrationInfo[]> {
  return invoke<AssistantIntegrationInfo[]>('get_assistant_integrations');
}

export function installAssistantHooks(
  agent: string,
  includeStatusline = false,
): Promise<AssistantIntegrationInfo> {
  return invoke<AssistantIntegrationInfo>('install_assistant_hooks', {
    agent,
    includeStatusline,
  });
}

export function uninstallAssistantHooks(agent: string): Promise<AssistantIntegrationInfo> {
  return invoke<AssistantIntegrationInfo>('uninstall_assistant_hooks', { agent });
}

export function syncAssistantSlots(slots: (string | null)[]): Promise<void> {
  return invoke<void>('sync_assistant_slots', { slots });
}

export interface SimulateAssistantPayload {
  session_id: string;
  agent: string;
  state: AgentState | 'end';
  tool?: string;
  project?: string;
  model?: string;
  context_pct?: number;
  cost_usd?: number;
  limit_pct?: number;
  label?: string;
}

export function simulateAssistantEvent(payload: SimulateAssistantPayload): Promise<void> {
  return invoke<void>('simulate_assistant_event', { payload });
}

export function clearAssistantSessions(): Promise<void> {
  return invoke<void>('clear_assistant_sessions');
}

export function encodeAgentGif(
  frames: string[],
  delayMs: number,
  size?: number,
): Promise<string> {
  return invoke<string>('encode_agent_gif', { frames, delayMs, size: size ?? null });
}
