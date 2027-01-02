import { invoke } from '@tauri-apps/api/core';

import type { McpServerSettingsUpdate, McpServerStatus } from '../types/mcpServer';

export async function getMcpServerStatus(): Promise<McpServerStatus> {
  return invoke<McpServerStatus>('get_mcp_server_status');
}

export async function updateMcpServerSettings(
  settings: McpServerSettingsUpdate,
): Promise<McpServerStatus> {
  return invoke<McpServerStatus>('update_mcp_server_settings', { settings });
}

export async function regenerateMcpServerToken(): Promise<McpServerStatus> {
  return invoke<McpServerStatus>('regenerate_mcp_server_token');
}
