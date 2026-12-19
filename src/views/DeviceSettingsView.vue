<script setup lang="ts">
import { computed } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import { useI18n } from 'vue-i18n';
import { ElMessage, ElMessageBox } from 'element-plus';
import { Monitor, SwitchButton, Operation, Picture, Odometer, Trophy, Timer, Delete } from '@element-plus/icons-vue';

import { btConnect, btDisconnect } from '../api/bluetooth';
import DeviceScreensNow from '../components/times-gate/DeviceScreensNow.vue';
import DeviceStatusDot from '../components/ui/DeviceStatusDot.vue';
import { useDevices, isTimesGate } from '../composables/useDevices';
import { reportWriteFailure, setBluetoothStatus, useDeviceStatus, bluetoothStatusKey } from '../composables/useDeviceStatus';
import {
  applyProfile,
  loadDeviceProfiles,
  profilesRevision,
  switchingProfileIps,
} from '../composables/useScreenProfiles';
import { invokeCommand } from '../api/times-gate';
import { isBluetoothDevice, isBluetoothRouteId, parseBluetoothAddress, parseDeviceIp } from '../utils/device';

const route = useRoute();
const router = useRouter();
const { t } = useI18n();
const { findByRouteId, hasScanned, forgetRemembered, forgetBluetooth } = useDevices();

const routeId = computed(() => route.params.id as string);
const device = computed(() => findByRouteId(routeId.value));
const isBt = computed(() => isBluetoothDevice(device.value) || isBluetoothRouteId(routeId.value));
const btAddress = computed(() => parseBluetoothAddress(routeId.value));
const deviceIp = computed(() => (isBt.value ? null : parseDeviceIp(routeId.value)));
const btStatus = useDeviceStatus(() => (btAddress.value ? bluetoothStatusKey(btAddress.value) : null));
const btConnected = computed(() => btStatus.value === 'online');

const title = computed(() => device.value?.name ?? btAddress.value ?? deviceIp.value ?? decodeURIComponent(routeId.value));

// Screens editor is Times Gate specific; show it for unknown Wi-Fi devices too until discovery finishes.
const showScreens = computed(() => !isBt.value && (!hasScanned.value || !device.value || isTimesGate(device.value)));

// The screen editor shows what is on the device in its own strip.
const showScreensNow = computed(() => showScreens.value && route.name !== 'DisplaySettings');

const profileStore = computed(() => {
  void profilesRevision.value;
  return deviceIp.value && showScreens.value ? loadDeviceProfiles(deviceIp.value) : { activeId: null, profiles: [] };
});
const isSwitchingProfile = computed(() => (deviceIp.value ? !!switchingProfileIps.value[deviceIp.value] : false));

async function handleProfileSwitch(profileId: string) {
  if (!deviceIp.value || !profileId) return;
  const profile = profileStore.value.profiles.find((p) => p.id === profileId);
  const ok = await applyProfile(deviceIp.value, profileId);
  if (profile) {
    if (ok) ElMessage.success(t('profiles.switched', { name: profile.name }));
    else ElMessage.warning(t('profiles.switchPartial', { name: profile.name }));
  }
}

const tabs = computed(() => {
  if (isBt.value) {
    return [{ key: 'common', label: t('device.tabs.control'), icon: Operation }];
  }
  return [
    { key: 'common', label: t('device.tabs.control'), icon: Operation },
    ...(showScreens.value ? [{ key: 'display', label: t('device.tabs.screens'), icon: Picture }] : []),
    { key: 'system', label: t('device.tabs.pcMonitor'), icon: Odometer },
    // Game screens use the Times Gate's five-screen layout.
    ...(showScreens.value ? [{ key: 'games', label: t('device.tabs.games'), icon: Trophy }] : []),
    { key: 'tools', label: t('device.tabs.tools'), icon: Timer },
  ];
});

async function handleBtToggleConnect() {
  if (!btAddress.value) return;
  try {
    if (btConnected.value) {
      await btDisconnect(btAddress.value);
      setBluetoothStatus(btAddress.value, 'disconnected');
    } else {
      const diag = await btConnect(btAddress.value);
      setBluetoothStatus(btAddress.value, diag.connected ? 'online' : 'disconnected');
    }
  } catch (error) {
    setBluetoothStatus(btAddress.value, 'unreachable');
    ElMessage.error(String(error));
  }
}

async function handleForget() {
  const current = device.value;
  if (!current) return;
  if (isBt.value && btAddress.value) {
    try {
      await ElMessageBox.confirm(t('device.forgetConfirm', { name: current.name }), t('device.forget'), {
        confirmButtonText: t('device.forget'),
        cancelButtonText: t('common.cancel'),
        type: 'warning',
      });
    } catch {
      return;
    }
    await forgetBluetooth(btAddress.value);
    router.push('/');
    return;
  }
  if (!current.ip_address) return;
  try {
    await ElMessageBox.confirm(t('device.forgetConfirm', { name: current.name }), t('device.forget'), {
      confirmButtonText: t('device.forget'),
      cancelButtonText: t('common.cancel'),
      type: 'warning',
    });
  } catch {
    return;
  }
  forgetRemembered(current.ip_address);
  router.push('/');
}

async function handleReboot() {
  if (!deviceIp.value) return;
  try {
    await ElMessageBox.confirm(t('device.rebootConfirm'), t('device.reboot'), {
      confirmButtonText: t('device.reboot'),
      cancelButtonText: t('common.cancel'),
      type: 'warning',
    });
  } catch {
    return;
  }
  try {
    await invokeCommand('reboot_device', { ipAddress: deviceIp.value });
    ElMessage.success(t('device.rebootSent'));
  } catch (error) {
    reportWriteFailure(deviceIp.value, error);
  }
}
</script>

<template>
  <div class="app-page device-page">
    <header class="device-hero app-card">
      <div class="hero-icon">
        <el-icon><Monitor /></el-icon>
      </div>
      <div class="hero-text">
        <div class="hero-title-row">
          <h1 class="app-page-title">{{ title }}</h1>
          <el-tag v-if="device" size="small" effect="plain" round>{{ device.device_type }}</el-tag>
          <el-tag v-if="isBt" size="small" type="info" effect="plain" round>Bluetooth</el-tag>
        </div>
        <div class="hero-meta">
          <DeviceStatusDot :ip="deviceIp" :bt-address="btAddress" label class="meta-item" />
          <span v-if="deviceIp" class="meta-item app-mono">{{ deviceIp }}</span>
          <span v-if="btAddress" class="meta-item app-mono">{{ btAddress }}</span>
          <span v-else-if="device?.mac_address" class="meta-item app-mono">{{ device.mac_address }}</span>
        </div>
      </div>
      <div class="hero-actions">
        <el-select
          v-if="profileStore.profiles.length > 0"
          :model-value="profileStore.activeId ?? ''"
          :placeholder="t('profiles.switcherPlaceholder')"
          :loading="isSwitchingProfile"
          :disabled="isSwitchingProfile"
          class="profile-switcher"
          @change="handleProfileSwitch"
        >
          <el-option
            v-for="p in profileStore.profiles"
            :key="p.id"
            :label="p.name"
            :value="p.id"
          />
        </el-select>
        <el-tooltip v-if="device?.remembered" :content="t('device.forgetHint')" placement="bottom">
          <el-button :icon="Delete" @click="handleForget">{{ t('device.forget') }}</el-button>
        </el-tooltip>
        <el-button v-if="isBt" :type="btConnected ? 'default' : 'primary'" @click="handleBtToggleConnect">
          {{ btConnected ? t('bluetooth.disconnect') : t('bluetooth.connect') }}
        </el-button>
        <el-button v-else :icon="SwitchButton" :disabled="!deviceIp" @click="handleReboot">
          {{ t('device.reboot') }}
        </el-button>
      </div>
    </header>

    <DeviceScreensNow v-if="showScreensNow && deviceIp" :device-ip="deviceIp" />

    <nav class="tabs" role="tablist">
      <router-link v-for="tab in tabs" :key="tab.key" :to="`/device/${routeId}/${tab.key}`" class="tab"
        active-class="is-active" role="tab">
        <el-icon><component :is="tab.icon" /></el-icon>
        {{ tab.label }}
      </router-link>
    </nav>

    <router-view v-slot="{ Component }">
      <component :is="Component" v-if="Component" :key="route.fullPath" />
    </router-view>
  </div>
</template>

<style scoped>
.device-hero {
  display: flex;
  align-items: center;
  gap: 16px;
  padding: 18px 20px;
}

.hero-icon {
  width: 52px;
  height: 52px;
  flex-shrink: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  border-radius: 14px;
  background: var(--app-screen-bezel);
  color: #fff;
  font-size: 24px;
  box-shadow: inset 0 0 0 1px rgba(255, 255, 255, 0.08);
}

.hero-text {
  flex: 1;
  min-width: 0;
}

.hero-title-row {
  display: flex;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
}

.hero-meta {
  display: flex;
  flex-wrap: wrap;
  gap: 6px 18px;
  margin-top: 4px;
  color: var(--el-text-color-secondary);
  font-size: 13px;
}

.meta-item {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.hero-actions {
  display: flex;
  align-items: center;
  gap: 8px;
}

.profile-switcher {
  width: 170px;
}

.tabs {
  display: flex;
  gap: 4px;
  padding: 4px;
  border-radius: var(--app-radius);
  background: var(--el-fill-color-light);
  border: 1px solid var(--el-border-color-light);
  align-self: flex-start;
}

.tab {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  padding: 7px 16px;
  border-radius: 9px;
  color: var(--el-text-color-regular);
  text-decoration: none;
  font-weight: 500;
  transition: background-color 0.15s, color 0.15s;
}

.tab:hover {
  color: var(--el-text-color-primary);
}

.tab.is-active {
  background: var(--el-bg-color);
  color: var(--el-color-primary);
  box-shadow: var(--app-shadow);
}

@media (max-width: 640px) {
  .device-hero {
    flex-wrap: wrap;
  }

  .tabs {
    align-self: stretch;
  }

  .tab {
    flex: 1;
    justify-content: center;
    padding: 7px 8px;
  }
}
</style>
