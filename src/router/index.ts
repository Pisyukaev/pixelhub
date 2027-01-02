import { createRouter, createWebHistory } from 'vue-router';
import HomeView from '../views/HomeView.vue';
import AppSettingsView from '../views/AppSettingsView.vue';
import DeviceSettingsView from '../views/DeviceSettingsView.vue';
import CommonSettingsView from '../views/CommonSettingsView.vue';
import GalleryView from '../views/GalleryView.vue';
import DisplaySettingsView from '../views/DisplaySettingsView.vue';
import SystemMetricsView from '../views/SystemMetricsView.vue';
import GamesView from '../views/GamesView.vue';
import MediaView from '../views/MediaView.vue';
import AssistantsView from '../views/AssistantsView.vue';
import ToolsView from '../views/ToolsView.vue';

const router = createRouter({
  history: createWebHistory(),
  routes: [
    {
      path: '/',
      name: 'Home',
      component: HomeView,
    },
    {
      path: '/settings',
      name: 'AppSettings',
      component: AppSettingsView,
    },
    {
      path: '/device/:id',
      component: DeviceSettingsView,
      props: true,
      children: [
        {
          path: '',
          redirect: (to) => {
            return { path: `/device/${to.params.id}/common` };
          },
        },
        {
          path: 'common',
          name: 'CommonSettings',
          component: CommonSettingsView,
        },
        {
          path: 'gallery',
          name: 'DeviceGallery',
          component: GalleryView,
        },
        {
          path: 'display',
          name: 'DisplaySettings',
          component: DisplaySettingsView,
        },
        {
          path: 'system',
          name: 'SystemMetrics',
          component: SystemMetricsView,
        },
        {
          path: 'games',
          name: 'Games',
          component: GamesView,
        },
        {
          path: 'media',
          name: 'Media',
          component: MediaView,
        },
        {
          path: 'assistants',
          name: 'Assistants',
          component: AssistantsView,
        },
        {
          path: 'tools',
          name: 'DeviceTools',
          component: ToolsView,
        },
      ],
    },
  ],
});

router.onError((error) => {
  console.error('Router error:', error);
});

export default router;
