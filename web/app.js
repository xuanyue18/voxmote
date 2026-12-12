(() => {
  'use strict';

  const BUTTON_LABELS = {
    dpad_up: '方向上',
    dpad_down: '方向下',
    dpad_left: '方向左',
    dpad_right: '方向右',
    dpad_center: '确认 (OK)',
    back: '返回',
    voice: '语音键',
    home: '主页',
    mute: '静音',
    youtube: 'YouTube',
    netflix: 'Netflix',
    power: '电源',
    input: '信号源',
    vol_up: '音量 +',
    vol_down: '音量 -',
  };

  function getButtonBadgeMeta(btnId) {
    if (btnId === 'voice') {
      return {
        cls: 'is-voice',
        svg: '<svg viewBox="0 0 24 24"><circle cx="8" cy="10.2" r="3.5" fill="#4285f4"/><circle cx="15.6" cy="7.6" r="1.75" fill="#ea4335"/><circle cx="15.3" cy="14.1" r="2.25" fill="#fbbc05"/><circle cx="19.9" cy="10.3" r="1.15" fill="#34a853"/></svg>',
      };
    }
    if (btnId === 'youtube') {
      return {
        cls: 'is-youtube',
        svg: '<svg viewBox="0 0 24 24"><rect x="2.5" y="5.5" width="19" height="13" rx="4.2" fill="#e5484d"/><path d="M10.2 9.1l5.1 2.9-5.1 2.9V9.1z" fill="#ffffff"/></svg>',
      };
    }
    if (btnId === 'netflix') {
      return {
        cls: 'is-netflix',
        svg: '<svg viewBox="0 0 24 24"><path d="M7.2 18.5V5.5h2.6l4.4 8.2V5.5h2.6v13h-2.5l-4.5-8.4v8.4H7.2z" fill="#d92d20"/></svg>',
      };
    }
    if (btnId === 'power') {
      return {
        cls: 'is-power',
        svg: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M12 3.5v7.5"/><path d="M7.4 6.6a7 7 0 1 0 9.2 0"/></svg>',
      };
    }
    if (btnId === 'input') {
      return {
        cls: '',
        svg: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><rect x="3.5" y="5.5" width="17" height="13" rx="2.5"/><path d="M3.5 12h9.5"/><path d="M10 9l3 3-3 3"/></svg>',
      };
    }
    if (btnId === 'vol_up' || btnId === 'vol_down') {
      return {
        cls: '',
        svg:
          btnId === 'vol_up'
            ? '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M11 5L6 9H3v6h3l5 4V5z"/><path d="M15.5 12h6M18.5 9v6"/></svg>'
            : '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M11 5L6 9H3v6h3l5 4V5z"/><path d="M15.5 12h6"/></svg>',
      };
    }
    if (btnId.startsWith('dpad_')) {
      return {
        cls: '',
        svg: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="8"/><circle cx="12" cy="12" r="2.5" fill="currentColor" stroke="none"/></svg>',
      };
    }
    return {
      cls: '',
      svg: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="4" y="4" width="16" height="16" rx="4"/><circle cx="12" cy="12" r="3"/></svg>',
    };
  }

  function updateGainTrackFill(sliderEl, val) {
    if (!sliderEl) return;
    const min = parseFloat(sliderEl.min || '0.5');
    const max = parseFloat(sliderEl.max || '5.0');
    const pct = Math.max(0, Math.min(100, ((val - min) / (max - min)) * 100));
    sliderEl.style.setProperty('--range-pct', `${pct.toFixed(1)}%`);
  }

  const ACTION_PLACEHOLDERS = {
    shortcut: '例如 Ctrl+C 或点右侧「录键」',
    niri: '例如 toggle-overview',
    macro: '逗号分隔步骤，如 Ctrl+A, 50ms, Ctrl+C（可点对照表选模板）',
    shell: '输入命令，如 notify-send "VoxMote"（可点对照表选模板）',
  };

  const NIRI_PRESETS = [
    { command: 'toggle-overview', label: '切换窗口总览' },
    { command: 'focus-column-left', label: '切到左侧窗口' },
    { command: 'focus-column-right', label: '切到右侧窗口' },
    { command: 'focus-workspace-up', label: '切到上方工作区' },
    { command: 'focus-workspace-down', label: '切到下方工作区' },
    { command: 'maximize-column', label: '最大化 / 还原当前列' },
    { command: 'fullscreen-window', label: '窗口全屏切换' },
    { command: 'center-column', label: '当前列居中' },
    { command: 'close-window', label: '关闭当前窗口' },
    { command: 'screenshot', label: '区域截图' },
    { command: 'screenshot-screen', label: '截取当前屏幕' },
    { command: 'screenshot-window', label: '截取当前窗口' },
    { command: 'move-column-left', label: '向左移动窗口' },
    { command: 'move-column-right', label: '向右移动窗口' },
    { command: 'toggle-window-floating', label: '切换浮动 / 平铺' },
    { command: 'switch-preset-column-width', label: '切换预设列宽' },
  ];

  const NIRI_LABEL_MAP = Object.fromEntries(NIRI_PRESETS.map((x) => [x.command, x.label]));

  const SHORTCUT_LABEL_MAP = {
    enter: '回车确认',
    'shift+enter': '换行',
    space: '空格 / 播放暂停',
    esc: '取消 (Esc)',
    backspace: '退格删除',
    delete: '删除 (Delete)',
    tab: 'Tab 切换/补全',
    'shift+tab': '反向切换',
    up: '方向上',
    down: '方向下',
    left: '方向左',
    right: '方向右',
    pageup: '向上翻页',
    pagedown: '向下翻页',
    home: '回到顶部',
    end: '跳到底部',
    f: '视频全屏 (F)',
    'ctrl+c': '复制 / 中断',
    'ctrl+v': '粘贴',
    'ctrl+a': '全选',
    'ctrl+z': '撤销',
    'ctrl+shift+z': '重做',
    'ctrl+w': '关闭标签',
    'ctrl+t': '新建标签',
    'ctrl+shift+t': '恢复标签',
    'ctrl+tab': '下个标签',
    'ctrl+shift+tab': '上个标签',
    'ctrl+l': '地址栏 / 清屏',
    'ctrl+r': '刷新页面',
    'ctrl+u': '清空当前行',
    'ctrl+d': '退出 / EOF',
    'ctrl+shift+v': '终端粘贴',
    'ctrl+shift+c': '终端复制',
    'alt+left': '网页后退',
    'alt+right': '网页前进',
    playpause: '播放 / 暂停',
    nextsong: '下一曲',
    prevsong: '上一曲',
    previoussong: '上一曲',
    stopcd: '停止播放',
    volumeup: '音量 +',
    volumedown: '音量 -',
    mute: '静音',
    super: 'Super 键',
  };

  const REF_CATEGORIES = [
    {
      id: 'edit',
      label: '常用编辑',
      kind: 'items',
      items: [
        { label: '复制', type: 'shortcut', value: 'Ctrl+C' },
        { label: '粘贴', type: 'shortcut', value: 'Ctrl+V' },
        { label: '全选', type: 'shortcut', value: 'Ctrl+A' },
        { label: '撤销', type: 'shortcut', value: 'Ctrl+Z' },
        { label: '重做', type: 'shortcut', value: 'Ctrl+Shift+Z' },
        { label: '回车', type: 'shortcut', value: 'Enter' },
        { label: '换行', type: 'shortcut', value: 'Shift+Enter' },
        { label: '退格', type: 'shortcut', value: 'Backspace' },
        { label: '删除', type: 'shortcut', value: 'Delete' },
        { label: '取消', type: 'shortcut', value: 'Esc' },
        { label: '空格', type: 'shortcut', value: 'Space' },
        { label: '切换', type: 'shortcut', value: 'Tab' },
        { label: '反向切换', type: 'shortcut', value: 'Shift+Tab' },
      ],
    },
    {
      id: 'browser',
      label: '浏览器',
      kind: 'items',
      items: [
        { label: '关闭标签', type: 'shortcut', value: 'Ctrl+W' },
        { label: '恢复标签', type: 'shortcut', value: 'Ctrl+Shift+T' },
        { label: '新建标签', type: 'shortcut', value: 'Ctrl+T' },
        { label: '下个标签', type: 'shortcut', value: 'Ctrl+Tab' },
        { label: '上个标签', type: 'shortcut', value: 'Ctrl+Shift+Tab' },
        { label: '地址栏', type: 'shortcut', value: 'Ctrl+L' },
        { label: '刷新', type: 'shortcut', value: 'Ctrl+R' },
        { label: '网页后退', type: 'shortcut', value: 'Alt+Left' },
        { label: '网页前进', type: 'shortcut', value: 'Alt+Right' },
        { label: '向上翻页', type: 'shortcut', value: 'PageUp' },
        { label: '向下翻页', type: 'shortcut', value: 'PageDown' },
        { label: '回到顶部', type: 'shortcut', value: 'Home' },
        { label: '跳到底部', type: 'shortcut', value: 'End' },
        { label: '视频全屏', type: 'shortcut', value: 'F' },
      ],
    },
    {
      id: 'terminal',
      label: '终端 / AI',
      kind: 'items',
      items: [
        { label: '终端粘贴', type: 'shortcut', value: 'Ctrl+Shift+V' },
        { label: '终端复制', type: 'shortcut', value: 'Ctrl+Shift+C' },
        { label: '强制中断', type: 'shortcut', value: 'Ctrl+C' },
        { label: '清屏', type: 'shortcut', value: 'Ctrl+L' },
        { label: '清空当前行', type: 'shortcut', value: 'Ctrl+U' },
        { label: '退出 / EOF', type: 'shortcut', value: 'Ctrl+D' },
        { label: '反向模式切换', type: 'shortcut', value: 'Shift+Tab' },
        { label: '回车发送', type: 'shortcut', value: 'Enter' },
        { label: '多行换行', type: 'shortcut', value: 'Shift+Enter' },
        { label: '取消退出', type: 'shortcut', value: 'Esc' },
      ],
    },
    {
      id: 'media',
      label: '媒体音量',
      kind: 'items',
      items: [
        { label: '播放 / 暂停', type: 'shortcut', value: 'PlayPause' },
        { label: '下一曲', type: 'shortcut', value: 'NextSong' },
        { label: '上一曲', type: 'shortcut', value: 'PrevSong' },
        { label: '音量 +', type: 'shortcut', value: 'VolumeUp' },
        { label: '音量 -', type: 'shortcut', value: 'VolumeDown' },
        { label: '静音', type: 'shortcut', value: 'Mute' },
        { label: '停止播放', type: 'shortcut', value: 'StopCD' },
      ],
    },
    {
      id: 'niri',
      label: 'Niri 窗口',
      kind: 'items',
      items: NIRI_PRESETS.map((p) => ({
        label: p.label,
        type: 'niri',
        value: p.command,
      })),
    },
    {
      id: 'templates',
      label: '宏 / Shell',
      kind: 'sections',
      sections: [
        {
          title: '常用宏模板（多步组合键）',
          items: [
            {
              label: '全选并复制',
              sub: 'Ctrl+A → 50ms → Ctrl+C',
              type: 'macro',
              value: 'Ctrl+A, 50ms, Ctrl+C',
              steps: [
                { kind: 'shortcut', keys: 'Ctrl+A' },
                { kind: 'delay', ms: 50 },
                { kind: 'shortcut', keys: 'Ctrl+C' },
              ],
            },
            {
              label: '全选并粘贴',
              sub: 'Ctrl+A → 50ms → Ctrl+V',
              type: 'macro',
              value: 'Ctrl+A, 50ms, Ctrl+V',
              steps: [
                { kind: 'shortcut', keys: 'Ctrl+A' },
                { kind: 'delay', ms: 50 },
                { kind: 'shortcut', keys: 'Ctrl+V' },
              ],
            },
            {
              label: '清空行并回车',
              sub: 'Ctrl+U → 40ms → Enter',
              type: 'macro',
              value: 'Ctrl+U, 40ms, Enter',
              steps: [
                { kind: 'shortcut', keys: 'Ctrl+U' },
                { kind: 'delay', ms: 40 },
                { kind: 'shortcut', keys: 'Enter' },
              ],
            },
            {
              label: '复制并切下个标签',
              sub: 'Ctrl+C → 60ms → Ctrl+Tab',
              type: 'macro',
              value: 'Ctrl+C, 60ms, Ctrl+Tab',
              steps: [
                { kind: 'shortcut', keys: 'Ctrl+C' },
                { kind: 'delay', ms: 60 },
                { kind: 'shortcut', keys: 'Ctrl+Tab' },
              ],
            },
          ],
        },
        {
          title: '实用 Shell 命令模板',
          items: [
            {
              label: '锁屏',
              sub: '锁定当前桌面会话',
              type: 'shell',
              value: 'loginctl lock-session',
            },
            {
              label: '打开终端',
              sub: '自动启动本机常用终端',
              type: 'shell',
              value: 'kitty || foot || alacritty || xdg-terminal-exec',
            },
            {
              label: '发送系统通知',
              sub: '弹出桌面提醒测试',
              type: 'shell',
              value: 'notify-send "VoxMote" "遥控器动作已触发"',
            },
            {
              label: '静音切换 (PipeWire)',
              sub: 'wpctl 切换默认输出静音',
              type: 'shell',
              value: 'wpctl set-mute @DEFAULT_AUDIO_SINK@ toggle',
            },
          ],
        },
      ],
    },
    {
      id: 'syntax',
      label: '键名语法',
      kind: 'syntax',
      groups: [
        {
          name: '修饰键',
          note: '用 + 组合，如 Ctrl+Shift+V、Super+Q（不区分大小写）',
          keys: ['Ctrl', 'Alt', 'Shift', 'Super', 'Win'],
        },
        {
          name: '方向与导航键',
          note: '点击任意键名可直接填入',
          keys: ['Up', 'Down', 'Left', 'Right', 'Home', 'End', 'PageUp', 'PageDown', 'Insert', 'Delete'],
        },
        {
          name: '常用控制键',
          note: '单独 Esc 可直接在此点选',
          keys: ['Enter', 'Space', 'Tab', 'Backspace', 'Esc', 'CapsLock', 'PrintScreen', 'ScrollLock', 'Pause', 'Menu'],
        },
        {
          name: '功能键 (F1 ~ F12)',
          note: '支持搭配修饰键如 Alt+F4、Ctrl+F5',
          keys: ['F1', 'F2', 'F3', 'F4', 'F5', 'F6', 'F7', 'F8', 'F9', 'F10', 'F11', 'F12'],
        },
        {
          name: '媒体与音量键',
          note: '系统级媒体键码',
          keys: ['PlayPause', 'NextSong', 'PrevSong', 'StopCD', 'VolumeUp', 'VolumeDown', 'Mute'],
        },
        {
          name: '符号与字母数字',
          note: '字母 A~Z、数字 0~9 均可直接输入',
          keys: [
            'Minus',
            'Equal',
            'BracketLeft',
            'BracketRight',
            'Semicolon',
            'Quote',
            'Backquote',
            'Backslash',
            'Comma',
            'Period',
            'Slash',
          ],
        },
      ],
    },
  ];

  const state = {
    status: null,
    config: null,
    selectedProfileId: 'default',
    selectedButtonId: 'voice',
    hoveredButtonId: null,
    activeSlot: 'short', // 'short' | 'long' (target for reference sheet)
    recordingSlot: null, // null | 'short' | 'long'
    recordingPrevValue: '',
    refModalOpen: false,
    refCategory: 'edit',
    profileEditorMode: null, // null | 'edit' | 'create'
    deleteArmed: false,
    resetDefaultsArmed: false,
    resetDefaultsTimer: null,
    captureArmed: false,
    btModalOpen: false,
    btScanning: false,
    testAudioUrl: null,
    testAudioEl: null,
    savingTimer: null,
    gainTimer: null,
    statusFetchTimer: null,
    btFetchTimer: null,
    toastTimer: null,
    badgeTimers: new Map(),
    sse: null,
  };

  const $ = (id) => document.getElementById(id);

  // ---------- HTTP Helpers ----------
  async function api(url, opts = {}) {
    const init = {
      headers: { 'Content-Type': 'application/json' },
      ...opts,
    };
    if (init.body && typeof init.body !== 'string') {
      init.body = JSON.stringify(init.body);
    }
    const resp = await fetch(url, init);
    const data = await resp.json().catch(() => ({ ok: false, error: `HTTP ${resp.status}` }));
    if (!resp.ok || data.ok === false) {
      throw new Error(data.error || `请求失败 (${resp.status})`);
    }
    return data;
  }

  function showToast(msg, kind = 'info') {
    const el = $('toast');
    if (!el) return;
    el.textContent = msg;
    el.className = 'toast';
    if (kind === 'ok') el.classList.add('is-ok');
    if (kind === 'err') el.classList.add('is-err');
    clearTimeout(state.toastTimer);
    state.toastTimer = setTimeout(() => {
      el.classList.add('is-hidden');
    }, 2400);
  }

  function flashBadge(elId, text, isError = false) {
    const el = $(elId);
    if (!el) return;
    el.textContent = text;
    el.classList.toggle('is-error', isError);
    el.classList.add('is-visible');
    clearTimeout(state.badgeTimers.get(elId));
    state.badgeTimers.set(
      elId,
      setTimeout(() => {
        el.classList.remove('is-visible');
      }, 2000),
    );
  }

  // ---------- Profile Helpers ----------
  function shortProfileLabel(profile) {
    if (!profile) return '全局';
    if (profile.id === 'default') return '全局';
    if (profile.id === 'terminal-ai') return '终端';
    if (profile.id === 'browser') return '浏览器';
    return profile.name.length > 8 ? `${profile.name.slice(0, 8)}…` : profile.name;
  }

  function getSelectedProfile() {
    if (!state.config || !Array.isArray(state.config.profiles)) return null;
    return (
      state.config.profiles.find((p) => p.id === state.selectedProfileId) ||
      state.config.profiles.find((p) => p.is_default) ||
      state.config.profiles[0] ||
      null
    );
  }

  function getButtonLabel(btnId) {
    const list = state.status?.buttons || [];
    const found = list.find((b) => b.id === btnId);
    return found?.label || BUTTON_LABELS[btnId] || btnId;
  }

  // ---------- Renderers ----------
  function renderTopbar() {
    const remote = state.status?.remote || {};
    const uinputReady = state.status?.uinput_ready !== false;
    const dot = $('conn-dot');
    const led = $('remote-led');
    const battPill = $('battery-pill');
    const battText = $('battery-text');
    const btBtn = $('btn-open-bt');

    dot.classList.remove('is-online', 'is-offline', 'is-streaming', 'is-partial');
    led.classList.remove('is-online', 'is-streaming', 'is-partial');

    const hasEvdev = Boolean(remote.evdev_path);
    const errSuffix = remote.last_error ? `（${remote.last_error}）` : '';

    if (remote.streaming) {
      dot.classList.add('is-streaming');
      dot.title = '正在接收语音流';
      led.classList.add('is-streaming');
    } else if (remote.connected) {
      if (!uinputReady) {
        dot.classList.add('is-partial');
        dot.title = '遥控器已连接，但 /dev/uinput 虚拟键盘未就绪（按键暂无法输出）';
        led.classList.add('is-partial');
      } else {
        dot.classList.add('is-online');
        dot.title = remote.name ? `已连接 · ${remote.name}` : '已连接';
        led.classList.add('is-online');
      }
    } else if (hasEvdev) {
      dot.classList.add('is-partial');
      dot.title = `${remote.state_label || '按键已连 · 等待 ATVV 语音通道重连'}${errSuffix}`;
      led.classList.add('is-partial');
    } else {
      dot.classList.add('is-offline');
      dot.title = `${remote.state_label || '遥控器未连接'}${errSuffix}`;
    }

    if (remote.connected && typeof remote.battery_percent === 'number') {
      const pct = Math.max(0, Math.min(100, Math.round(remote.battery_percent)));
      battText.textContent = `${pct}%`;
      const battFill = $('battery-fill');
      if (battFill) {
        battFill.style.width = `${pct}%`;
        battFill.classList.toggle('is-low', pct <= 15);
        battFill.classList.toggle('is-warn', pct > 15 && pct <= 30);
      }
      battPill.classList.remove('is-hidden');
    } else {
      battPill.classList.add('is-hidden');
    }

    const voiceBtn = document.querySelector('.rkey[data-btn="voice"]');
    if (voiceBtn) {
      voiceBtn.classList.toggle('is-streaming', Boolean(remote.streaming));
    }

    btBtn.classList.toggle('is-connected', Boolean(remote.connected));
    btBtn.classList.toggle('is-active', Boolean(state.btScanning || state.btModalOpen));
  }

  function renderProfileSwitcher() {
    const container = $('profile-switcher');
    if (!container || !state.config) return;

    const liveProfileId = state.status?.niri?.active_profile_id || 'default';
    const profiles = state.config.profiles || [];
    if (!profiles.some((p) => p.id === state.selectedProfileId) && profiles.length > 0) {
      state.selectedProfileId = profiles[0].id;
    }

    container.innerHTML = '';
    for (const pf of profiles) {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'profile-tab';
      if (pf.id === state.selectedProfileId) {
        btn.classList.add('is-selected');
      }
      btn.title = pf.name;
      btn.dataset.profileId = pf.id;

      if (pf.id === liveProfileId) {
        const liveDot = document.createElement('span');
        liveDot.className = 'profile-live-dot';
        liveDot.title = 'Niri 当前命中';
        btn.appendChild(liveDot);
      }

      const label = document.createElement('span');
      label.textContent = shortProfileLabel(pf);
      btn.appendChild(label);

      btn.addEventListener('click', () => {
        state.selectedProfileId = pf.id;
        if (state.profileEditorMode === 'edit') {
          openProfileEditor('edit');
        } else {
          closeProfileEditor();
        }
        renderProfileSwitcher();
        renderButtonEditor();
        updateRemoteTooltips();
        renderRemoteHoverHint();
      });
      container.appendChild(btn);
    }
  }

  // ---------- Human-Readable Action Descriptions & Hover Hint ----------
  function formatMacroSteps(steps) {
    if (!Array.isArray(steps) || !steps.length) return '';
    return steps
      .map((s) => {
        if (s.kind === 'delay') return `${s.ms}ms`;
        if (s.kind === 'shortcut') return s.keys;
        return '';
      })
      .filter(Boolean)
      .join(', ');
  }

  function parseMacroSteps(text) {
    const raw = (text || '').trim();
    if (!raw) return [];
    const tokens = raw
      .split(/[,，;\n]|->|→/)
      .map((t) => t.trim())
      .filter(Boolean);
    const steps = [];
    for (const tok of tokens) {
      const delayMatch = tok.match(/^(?:delay\s*[:=]\s*)?(\d+)\s*ms$/i);
      if (delayMatch) {
        const ms = Math.max(10, Math.min(5000, parseInt(delayMatch[1], 10)));
        steps.push({ kind: 'delay', ms });
      } else {
        steps.push({ kind: 'shortcut', keys: tok });
      }
    }
    return steps;
  }

  function describeActionZh(action, profileId = '') {
    if (!action || action.type === 'none') return '';
    if (action.type === 'voice_input') {
      if (action.mode === 'hold') return '语音输入 (按住)';
      if (action.mode === 'toggle') return '语音输入 (切换)';
      return '语音输入';
    }
    if (action.type === 'niri') {
      const cmd = (action.command || '').trim();
      return NIRI_LABEL_MAP[cmd] || (cmd ? `Niri: ${cmd}` : 'Niri 动作');
    }
    if (action.type === 'macro') {
      const steps = action.steps || [];
      if (!steps.length) return '空宏';
      const keys = steps.filter((s) => s.kind === 'shortcut').map((s) => s.keys);
      return keys.length ? `宏：${keys.join(' → ')}` : `宏 (${steps.length} 步)`;
    }
    if (action.type === 'shell') {
      const cmd = (action.command || '').trim();
      if (!cmd) return 'Shell 命令';
      return `命令：${cmd.length > 22 ? `${cmd.slice(0, 22)}…` : cmd}`;
    }
    if (action.type === 'shortcut') {
      const keys = (action.keys || '').trim();
      if (!keys) return '';
      const norm = keys.toLowerCase().replace(/\s+/g, '');
      // Contextual refinement for terminal vs general
      if (profileId === 'terminal-ai') {
        if (norm === 'enter') return '回车发送';
        if (norm === 'ctrl+c') return '强制中断 (Ctrl+C)';
        if (norm === 'ctrl+l') return '清屏 (Ctrl+L)';
        if (norm === 'shift+tab') return '切换 AI 模式';
      }
      if (profileId === 'browser') {
        if (norm === 'space') return '播放 / 暂停';
        if (norm === 'left') return '视频快退';
        if (norm === 'right') return '视频快进';
      }
      if (norm === 'ctrl+c') return '复制 (Ctrl+C)';
      if (norm === 'ctrl+l') return '地址栏 (Ctrl+L)';
      return SHORTCUT_LABEL_MAP[norm] || keys;
    }
    return '';
  }

  function formatButtonSummary(btnId) {
    const profile = getSelectedProfile();
    const binding = profile?.bindings?.[btnId];
    if (!binding) return '未配置';
    const shortDesc = describeActionZh(binding.short_press, profile?.id);
    const longDesc = describeActionZh(binding.long_press, profile?.id);
    const parts = [];
    if (shortDesc) parts.push(`短按：${shortDesc}`);
    if (longDesc) parts.push(`长按：${longDesc}`);
    return parts.length ? parts.join(' · ') : '未配置（禁用）';
  }

  function updateRemoteTooltips() {
    document.querySelectorAll('.rkey[data-btn]').forEach((el) => {
      const btnId = el.dataset.btn;
      const name = getButtonLabel(btnId);
      const summary = formatButtonSummary(btnId);
      el.title = `${name} — ${summary}`;
    });
  }

  function renderRemoteHoverHint() {
    const box = $('remote-hover-hint');
    const nameEl = $('remote-hover-name');
    const descEl = $('remote-hover-desc');
    if (!box || !nameEl || !descEl) return;
    const btnId = state.hoveredButtonId || state.selectedButtonId;
    nameEl.textContent = getButtonLabel(btnId);
    descEl.textContent = formatButtonSummary(btnId);
    box.classList.toggle('is-hovering', Boolean(state.hoveredButtonId));
  }

  // ---------- Niri Preset Select Population ----------
  function populateNiriPresetSelects() {
    ['short', 'long'].forEach((prefix) => {
      const sel = $(`${prefix}-niri-preset`);
      if (!sel) return;
      sel.innerHTML = '';
      for (const item of NIRI_PRESETS) {
        const opt = document.createElement('option');
        opt.value = item.command;
        opt.textContent = item.label;
        sel.appendChild(opt);
      }
      const customOpt = document.createElement('option');
      customOpt.value = '__custom__';
      customOpt.textContent = '自定义 Niri 命令…';
      sel.appendChild(customOpt);
    });
  }

  function syncNiriSelectToCmd(prefix, command) {
    const sel = $(`${prefix}-niri-preset`);
    const input = $(`${prefix}-niri-cmd`);
    const cmd = (command || '').trim();
    if (input) input.value = cmd;
    if (!sel) return;
    if (NIRI_LABEL_MAP[cmd]) {
      sel.value = cmd;
    } else {
      sel.value = '__custom__';
    }
  }

  // ---------- Keyboard Shortcut Recorder ----------
  function keyboardEventToKeyToken(e) {
    const code = e.code || '';
    const key = e.key || '';

    // Pure modifier keys do not complete a combo on their own
    if (
      key === 'Control' ||
      key === 'Alt' ||
      key === 'Shift' ||
      key === 'Meta' ||
      key === 'OS' ||
      code === 'ControlLeft' ||
      code === 'ControlRight' ||
      code === 'AltLeft' ||
      code === 'AltRight' ||
      code === 'ShiftLeft' ||
      code === 'ShiftRight' ||
      code === 'MetaLeft' ||
      code === 'MetaRight'
    ) {
      return null;
    }

    if (/^Key[A-Z]$/.test(code)) return code.slice(3);
    if (/^Digit[0-9]$/.test(code)) return code.slice(5);
    if (/^F([1-9]|1[0-2])$/.test(code)) return code;

    const codeMap = {
      Enter: 'Enter',
      NumpadEnter: 'Enter',
      Space: 'Space',
      Tab: 'Tab',
      Backspace: 'Backspace',
      Escape: 'Esc',
      Delete: 'Delete',
      Insert: 'Insert',
      Home: 'Home',
      End: 'End',
      PageUp: 'PageUp',
      PageDown: 'PageDown',
      ArrowUp: 'Up',
      ArrowDown: 'Down',
      ArrowLeft: 'Left',
      ArrowRight: 'Right',
      CapsLock: 'CapsLock',
      PrintScreen: 'PrintScreen',
      ScrollLock: 'ScrollLock',
      Pause: 'Pause',
      ContextMenu: 'Menu',
      Minus: 'Minus',
      Equal: 'Equal',
      BracketLeft: 'BracketLeft',
      BracketRight: 'BracketRight',
      Backslash: 'Backslash',
      Semicolon: 'Semicolon',
      Quote: 'Quote',
      Backquote: 'Backquote',
      Comma: 'Comma',
      Period: 'Period',
      Slash: 'Slash',
      MediaPlayPause: 'PlayPause',
      MediaTrackNext: 'NextSong',
      MediaTrackPrevious: 'PrevSong',
      MediaStop: 'StopCD',
      AudioVolumeUp: 'VolumeUp',
      AudioVolumeDown: 'VolumeDown',
      AudioVolumeMute: 'Mute',
    };
    if (codeMap[code]) return codeMap[code];

    const keyMap = {
      Enter: 'Enter',
      ' ': 'Space',
      Tab: 'Tab',
      Backspace: 'Backspace',
      Escape: 'Esc',
      Delete: 'Delete',
      Insert: 'Insert',
      Home: 'Home',
      End: 'End',
      PageUp: 'PageUp',
      PageDown: 'PageDown',
      ArrowUp: 'Up',
      ArrowDown: 'Down',
      ArrowLeft: 'Left',
      ArrowRight: 'Right',
      MediaPlayPause: 'PlayPause',
      MediaTrackNext: 'NextSong',
      MediaTrackPrevious: 'PrevSong',
      MediaStop: 'StopCD',
      AudioVolumeUp: 'VolumeUp',
      AudioVolumeDown: 'VolumeDown',
      AudioVolumeMute: 'Mute',
    };
    if (keyMap[key]) return keyMap[key];
    if (key.length === 1 && /^[a-zA-Z0-9]$/.test(key)) return key.toUpperCase();
    return null;
  }

  function startKeyRecording(slot) {
    if (state.recordingSlot === slot) {
      stopKeyRecording(true);
      return;
    }
    if (state.recordingSlot) {
      stopKeyRecording(true);
    }
    state.activeSlot = slot;
    state.recordingSlot = slot;
    const input = $(`${slot}-value`);
    const btn = $(`${slot}-record-btn`);
    state.recordingPrevValue = input ? input.value : '';
    if (input) {
      input.value = '';
      input.placeholder = '请按下键盘组合键… (Esc 取消)';
      input.classList.add('is-recording');
      input.readOnly = true;
      input.focus();
    }
    if (btn) {
      btn.classList.add('is-recording');
      const lbl = btn.querySelector('.record-label');
      if (lbl) lbl.textContent = '取消';
    }
  }

  function stopKeyRecording(restorePrevious = false) {
    const slot = state.recordingSlot;
    if (!slot) return;
    state.recordingSlot = null;
    const input = $(`${slot}-value`);
    const btn = $(`${slot}-record-btn`);
    if (input) {
      if (restorePrevious) {
        input.value = state.recordingPrevValue;
      }
      input.readOnly = false;
      input.classList.remove('is-recording');
      input.placeholder = ACTION_PLACEHOLDERS.shortcut;
    }
    if (btn) {
      btn.classList.remove('is-recording');
      const lbl = btn.querySelector('.record-label');
      if (lbl) lbl.textContent = '录键';
    }
  }

  function handleRecordKeydown(e) {
    if (!state.recordingSlot) return false;
    e.preventDefault();
    e.stopPropagation();

    const slot = state.recordingSlot;
    const input = $(`${slot}-value`);

    // Solo Escape cancels recording without changing existing binding
    if (e.key === 'Escape' && !e.ctrlKey && !e.altKey && !e.shiftKey && !e.metaKey) {
      stopKeyRecording(true);
      flashBadge('save-badge', '已取消录键');
      return true;
    }

    const mods = [];
    if (e.ctrlKey) mods.push('Ctrl');
    if (e.altKey) mods.push('Alt');
    if (e.shiftKey) mods.push('Shift');
    if (e.metaKey) mods.push('Super');

    const mainKey = keyboardEventToKeyToken(e);
    if (!mainKey) {
      if (input && mods.length) {
        input.value = `${mods.join('+')}+…`;
      }
      return true;
    }

    const combo = [...mods, mainKey].join('+');
    if (input) {
      input.value = combo;
    }
    stopKeyRecording(false);
    commitCurrentBinding(true);
    flashBadge('save-badge', `已录键：${combo}`);
    return true;
  }

  // ---------- Reference Sheet Modal ----------
  function openRefModal(preferredSlot = null) {
    if (state.recordingSlot) stopKeyRecording(true);
    if (preferredSlot === 'short' || preferredSlot === 'long') {
      state.activeSlot = preferredSlot;
    }
    state.refModalOpen = true;
    $('ref-modal').classList.remove('is-hidden');
    renderRefTargetToggle();
    renderRefTabs();
    renderRefBody();
  }

  function closeRefModal() {
    state.refModalOpen = false;
    $('ref-modal').classList.add('is-hidden');
  }

  function renderRefTargetToggle() {
    document.querySelectorAll('.seg-btn[data-ref-slot]').forEach((btn) => {
      const active = btn.dataset.refSlot === state.activeSlot;
      btn.classList.toggle('is-active', active);
      btn.setAttribute('aria-checked', active ? 'true' : 'false');
    });
  }

  function renderRefTabs() {
    const container = $('ref-tabs');
    if (!container) return;
    container.innerHTML = '';
    for (const cat of REF_CATEGORIES) {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'ref-tab';
      btn.setAttribute('role', 'tab');
      const active = cat.id === state.refCategory;
      btn.classList.toggle('is-active', active);
      btn.setAttribute('aria-selected', active ? 'true' : 'false');
      btn.textContent = cat.label;
      btn.addEventListener('click', () => {
        state.refCategory = cat.id;
        renderRefTabs();
        renderRefBody();
      });
      container.appendChild(btn);
    }
  }

  function applyRefItem(item) {
    const slot = state.activeSlot || 'short';
    let action;
    if (item.type === 'niri') {
      action = { type: 'niri', command: item.value };
    } else if (item.type === 'macro') {
      action = {
        type: 'macro',
        steps: item.steps ? JSON.parse(JSON.stringify(item.steps)) : parseMacroSteps(item.value),
      };
    } else if (item.type === 'shell') {
      action = { type: 'shell', command: item.value };
    } else {
      action = { type: 'shortcut', keys: item.value };
    }

    fillActionControls(slot, action);
    commitCurrentBinding(true);
    closeRefModal();
    const slotZh = slot === 'long' ? '长按' : '短按';
    showToast(`已填入${slotZh}：${item.label || item.value}`, 'ok');
  }

  function buildRefItemButton(item) {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'ref-item';

    const main = document.createElement('div');
    main.className = 'ref-item-main';
    const lbl = document.createElement('span');
    lbl.className = 'ref-item-label';
    lbl.textContent = item.label;
    main.appendChild(lbl);

    if (item.sub) {
      const sub = document.createElement('span');
      sub.className = 'ref-item-sub';
      sub.textContent = item.sub;
      main.appendChild(sub);
    }

    const code = document.createElement('span');
    code.className = 'ref-code';
    code.textContent = item.value;
    code.title = item.value;

    btn.appendChild(main);
    btn.appendChild(code);
    btn.addEventListener('click', () => applyRefItem(item));
    return btn;
  }

  function renderRefBody() {
    const body = $('ref-body');
    if (!body) return;
    const cat = REF_CATEGORIES.find((c) => c.id === state.refCategory) || REF_CATEGORIES[0];
    body.innerHTML = '';

    if (cat.kind === 'items') {
      const grid = document.createElement('div');
      grid.className = 'ref-grid';
      for (const item of cat.items) {
        grid.appendChild(buildRefItemButton(item));
      }
      body.appendChild(grid);
      return;
    }

    if (cat.kind === 'sections') {
      for (const sec of cat.sections) {
        const heading = document.createElement('div');
        heading.className = 'ref-section-title';
        heading.textContent = sec.title;
        body.appendChild(heading);

        const grid = document.createElement('div');
        grid.className = 'ref-grid';
        for (const item of sec.items) {
          grid.appendChild(buildRefItemButton(item));
        }
        body.appendChild(grid);
      }
      return;
    }

    if (cat.kind === 'syntax') {
      const list = document.createElement('div');
      list.className = 'ref-syntax-list';
      for (const grp of cat.groups) {
        const card = document.createElement('div');
        card.className = 'ref-syntax-group';

        const head = document.createElement('div');
        head.className = 'ref-syntax-head';
        const name = document.createElement('span');
        name.className = 'ref-syntax-name';
        name.textContent = grp.name;
        const note = document.createElement('span');
        note.className = 'ref-syntax-note';
        note.textContent = grp.note;
        head.appendChild(name);
        head.appendChild(note);
        card.appendChild(head);

        const chips = document.createElement('div');
        chips.className = 'ref-chips';
        for (const k of grp.keys) {
          const chip = document.createElement('button');
          chip.type = 'button';
          chip.className = 'ref-chip';
          chip.textContent = k;
          chip.title = `点击填入 ${k}`;
          chip.addEventListener('click', () => applyRefItem({ label: k, type: 'shortcut', value: k }));
          chips.appendChild(chip);
        }
        card.appendChild(chips);
        list.appendChild(card);
      }
      body.appendChild(list);
    }
  }

  function renderRemoteSelection() {
    document.querySelectorAll('.rkey[data-btn]').forEach((el) => {
      el.classList.toggle('is-selected', el.dataset.btn === state.selectedButtonId);
    });
    renderRemoteHoverHint();
  }

  function fillActionControls(prefix, action) {
    const typeEl = $(`${prefix}-type`);
    const textWrap = $(`${prefix}-text-wrap`);
    const valEl = $(`${prefix}-value`);
    const recBtn = $(`${prefix}-record-btn`);
    const niriWrap = $(`${prefix}-niri-wrap`);
    const voiceEl = $(`${prefix}-voice-mode`);
    const act = action || { type: 'none' };

    typeEl.value = act.type || 'none';
    valEl.disabled = false;

    textWrap.classList.add('is-hidden');
    recBtn.classList.add('is-hidden');
    niriWrap.classList.add('is-hidden');
    voiceEl.classList.add('is-hidden');

    if (act.type === 'none') {
      valEl.value = '';
    } else if (act.type === 'voice_input') {
      voiceEl.classList.remove('is-hidden');
      voiceEl.value = act.mode || '';
    } else if (act.type === 'niri') {
      niriWrap.classList.remove('is-hidden');
      syncNiriSelectToCmd(prefix, act.command || '');
    } else if (act.type === 'macro') {
      textWrap.classList.remove('is-hidden');
      valEl.placeholder = ACTION_PLACEHOLDERS.macro;
      valEl.value = formatMacroSteps(act.steps || []);
    } else if (act.type === 'shell') {
      textWrap.classList.remove('is-hidden');
      valEl.placeholder = ACTION_PLACEHOLDERS.shell;
      valEl.value = act.command || '';
    } else {
      // shortcut
      textWrap.classList.remove('is-hidden');
      recBtn.classList.remove('is-hidden');
      valEl.placeholder = ACTION_PLACEHOLDERS.shortcut;
      valEl.value = act.keys || '';
    }
  }

  function readActionControls(prefix) {
    const type = $(`${prefix}-type`).value;
    if (type === 'none') {
      return { type: 'none' };
    }
    if (type === 'voice_input') {
      const mode = $(`${prefix}-voice-mode`).value;
      return mode ? { type: 'voice_input', mode } : { type: 'voice_input' };
    }
    if (type === 'niri') {
      const cmd = $(`${prefix}-niri-cmd`).value.trim();
      return { type: 'niri', command: cmd };
    }
    if (type === 'macro') {
      const steps = parseMacroSteps($(`${prefix}-value`).value);
      return { type: 'macro', steps };
    }
    const val = $(`${prefix}-value`).value.trim();
    if (type === 'shortcut') {
      return { type: 'shortcut', keys: val };
    }
    if (type === 'shell') {
      return { type: 'shell', command: val };
    }
    return { type: 'none' };
  }

  function renderButtonEditor() {
    if (!state.config) return;
    const profile = getSelectedProfile();
    const btnId = state.selectedButtonId;
    const binding = profile?.bindings?.[btnId] || {
      short_press: { type: 'none' },
      long_press: null,
    };

    $('selected-btn-title').textContent = getButtonLabel(btnId);
    const badgeEl = $('selected-btn-badge');
    if (badgeEl) {
      const meta = getButtonBadgeMeta(btnId);
      badgeEl.className = `title-badge title-badge--key${meta.cls ? ` ${meta.cls}` : ''}`;
      badgeEl.innerHTML = meta.svg;
    }
    fillActionControls('short', binding.short_press || { type: 'none' });
    fillActionControls('long', binding.long_press || { type: 'none' });

    // Show keycode override pill only if customized, keeping card ultra clean
    const overrides = state.config.device?.keycode_overrides || {};
    const customCodes = Object.entries(overrides)
      .filter(([, mappedId]) => mappedId === btnId)
      .map(([code]) => code);
    const metaEl = $('keycode-meta');
    metaEl.innerHTML = '';
    if (customCodes.length > 0) {
      const pill = document.createElement('span');
      pill.className = 'meta-pill';
      const dot = document.createElement('span');
      dot.className = 'meta-pill-dot';
      const txt = document.createElement('span');
      txt.textContent = `已重绑键码：${customCodes.join(', ')}`;
      pill.appendChild(dot);
      pill.appendChild(txt);
      metaEl.appendChild(pill);
    }

    renderCaptureUi();
  }

  function renderCaptureUi() {
    const btn = $('btn-capture-key');
    const banner = $('capture-banner');
    const text = $('capture-banner-text');
    btn.classList.toggle('is-active', state.captureArmed);
    btn.textContent = state.captureArmed ? '取消捕获' : '捕获键码';
    banner.classList.toggle('is-hidden', !state.captureArmed);
    if (state.captureArmed) {
      text.textContent = `请按下遥控器实体键，将绑定为「${getButtonLabel(state.selectedButtonId)}」…`;
    }
  }

  function renderVoiceCard() {
    const wetypex = state.status?.wetypex || {};
    const audio = state.status?.audio || {};
    const remote = state.status?.remote || {};
    const voiceCfg = state.config?.voice || { mode: 'hold', audio_gain: 2.2 };

    const readyDot = $('voice-ready-dot');
    const ok = Boolean(audio.virtual_mic_ready && wetypex.installed);
    readyDot.classList.toggle('is-online', ok);
    readyDot.classList.toggle('is-offline', !ok);
    if (ok) {
      const atvvHint = remote.connected
        ? 'ATVV 语音通道已就绪'
        : remote.evdev_path
          ? 'ATVV 语音通道重连中'
          : '等待遥控器连接';
      readyDot.title = `VoxMote Remote Mic 就绪 · WeTypeX (${wetypex.voice_state || 'ok'}) · ${atvvHint}`;
    } else {
      readyDot.title = 'VoxMote Remote Mic 或 WeTypeX 未就绪';
    }

    const bindToggle = $('toggle-bind-mic');
    bindToggle.setAttribute('aria-checked', wetypex.bound_to_voxmote ? 'true' : 'false');

    const mode = voiceCfg.mode === 'toggle' ? 'toggle' : 'hold';
    document.querySelectorAll('.seg-btn[data-voice-mode]').forEach((b) => {
      const active = b.dataset.voiceMode === mode;
      b.classList.toggle('is-active', active);
      b.setAttribute('aria-checked', active ? 'true' : 'false');
    });

    const gain = typeof voiceCfg.audio_gain === 'number' ? voiceCfg.audio_gain : 2.2;
    const slider = $('voice-gain');
    if (document.activeElement !== slider) {
      slider.value = gain.toFixed(1);
    }
    updateGainTrackFill(slider, parseFloat(slider.value));
    $('voice-gain-val').textContent = `${gain.toFixed(1)}×`;
  }

  function renderPermissionsStrip() {
    const perms = state.status?.permissions || {};
    const uinputReady = state.status?.uinput_ready !== false;
    const notes = Array.isArray(perms.notes) ? perms.notes : [];
    const items = [
      { key: 'uinput_rw', label: 'uinput', ok: Boolean(perms.uinput_rw && uinputReady) },
      { key: 'input_devices_readable', label: 'evdev', ok: Boolean(perms.input_devices_readable) },
      { key: 'pipewire_ok', label: 'PipeWire', ok: Boolean(perms.pipewire_ok) },
      { key: 'bluez_ok', label: 'BlueZ', ok: Boolean(perms.bluez_ok) },
      { key: 'niri_ok', label: 'Niri', ok: Boolean(perms.niri_ok) },
      { key: 'wetypex_ok', label: 'WeTypeX', ok: Boolean(perms.wetypex_ok) },
    ];
    const container = $('perm-dots');
    container.innerHTML = '';
    for (const item of items) {
      const ok = item.ok;
      const span = document.createElement('span');
      span.className = 'perm-item';
      if (ok) {
        span.title = `${item.label} 正常`;
      } else if (item.key === 'uinput_rw') {
        span.title = 'uinput 不可用：无法读写 /dev/uinput 或虚拟键盘未就绪，请检查权限后点刷新';
      } else {
        span.title = notes.length ? `${item.label} 异常 · ${notes.join('；')}` : `${item.label} 异常`;
      }
      const dot = document.createElement('span');
      dot.className = `status-dot ${ok ? 'is-online' : 'is-offline'}`;
      const txt = document.createElement('span');
      txt.textContent = item.label;
      span.appendChild(dot);
      span.appendChild(txt);
      container.appendChild(span);
    }
  }

  // ---------- Config Persistence ----------
  async function persistConfig(badgeId = 'save-badge') {
    if (!state.config) return;
    try {
      const res = await api('/api/config', { method: 'PUT', body: state.config });
      state.config = res.config;
      flashBadge(badgeId, '已保存');
    } catch (e) {
      flashBadge(badgeId, e.message, true);
      showToast(e.message, 'err');
    }
  }

  function commitCurrentBinding(immediate = false) {
    const profile = getSelectedProfile();
    if (!profile) return;
    const btnId = state.selectedButtonId;
    const prev = profile.bindings?.[btnId] || {};

    const shortAction = readActionControls('short');
    const longAction = readActionControls('long');

    // Don't save incomplete empty shortcut/niri/shell/macro while user is still typing
    const isEmptyPending = (act) =>
      (act.type === 'shortcut' && !act.keys) ||
      ((act.type === 'niri' || act.type === 'shell') && !act.command) ||
      (act.type === 'macro' && (!act.steps || !act.steps.length));

    if (!profile.bindings) profile.bindings = {};
    profile.bindings[btnId] = {
      label: prev.label || getButtonLabel(btnId),
      short_press: isEmptyPending(shortAction) ? { type: 'none' } : shortAction,
      long_press:
        longAction.type === 'none' || isEmptyPending(longAction) ? null : longAction,
    };

    updateRemoteTooltips();
    renderRemoteHoverHint();

    clearTimeout(state.savingTimer);
    if (immediate) {
      persistConfig('save-badge');
    } else {
      state.savingTimer = setTimeout(() => persistConfig('save-badge'), 420);
    }
  }

  function disarmResetDefaults() {
    state.resetDefaultsArmed = false;
    clearTimeout(state.resetDefaultsTimer);
    const btn = $('btn-reset-defaults');
    if (btn) {
      btn.textContent = '恢复推荐预设';
      btn.classList.remove('neu-btn--armed');
    }
  }

  // ---------- Profile Editor (Inside Card 1) ----------
  function openProfileEditor(mode) {
    if (state.recordingSlot) stopKeyRecording(true);
    state.profileEditorMode = mode;
    state.deleteArmed = false;
    disarmResetDefaults();
    $('view-button-editor').classList.add('is-hidden');
    $('view-profile-editor').classList.remove('is-hidden');
    $('btn-edit-profile').classList.toggle('is-active', mode === 'edit');
    $('btn-add-profile').classList.toggle('is-active', mode === 'create');

    const nameEl = $('pf-name');
    const patEl = $('pf-patterns');
    const delBtn = $('btn-delete-profile');
    const resetBtn = $('btn-reset-defaults');

    if (mode === 'create') {
      $('profile-editor-title').textContent = '新建方案';
      nameEl.value = '';
      patEl.value = '';
      patEl.disabled = false;
      delBtn.classList.add('is-hidden');
      resetBtn.classList.add('is-hidden');
      nameEl.focus();
    } else {
      const pf = getSelectedProfile();
      if (!pf) return closeProfileEditor();
      $('profile-editor-title').textContent = '方案规则';
      nameEl.value = pf.name || '';
      patEl.value = (pf.app_id_patterns || []).join(', ');
      const isDefault = Boolean(pf.is_default || pf.id === 'default');
      patEl.disabled = isDefault;
      if (isDefault) {
        patEl.placeholder = '全局默认方案自动兜底';
      } else {
        patEl.placeholder = '例如 kitty, ghostty, ^code, orca';
      }
      delBtn.textContent = '删除方案';
      delBtn.classList.toggle('is-hidden', isDefault);
      resetBtn.classList.remove('is-hidden');
    }
  }

  function closeProfileEditor() {
    state.profileEditorMode = null;
    state.deleteArmed = false;
    disarmResetDefaults();
    $('view-profile-editor').classList.add('is-hidden');
    $('view-button-editor').classList.remove('is-hidden');
    $('btn-edit-profile').classList.remove('is-active');
    $('btn-add-profile').classList.remove('is-active');
  }

  async function handleResetDefaultProfiles() {
    const btn = $('btn-reset-defaults');
    if (!state.resetDefaultsArmed) {
      state.resetDefaultsArmed = true;
      btn.textContent = '确认恢复预设？';
      btn.classList.add('neu-btn--armed');
      clearTimeout(state.resetDefaultsTimer);
      state.resetDefaultsTimer = setTimeout(disarmResetDefaults, 4500);
      return;
    }
    btn.disabled = true;
    try {
      const res = await api('/api/profiles/reset-defaults', { method: 'POST' });
      state.config = res.config;
      disarmResetDefaults();
      closeProfileEditor();
      renderProfileSwitcher();
      renderButtonEditor();
      updateRemoteTooltips();
      renderRemoteHoverHint();
      showToast('已恢复三套推荐预设（已保留蓝牙、语音与自定义方案）', 'ok');
    } catch (e) {
      showToast(e.message, 'err');
      disarmResetDefaults();
    } finally {
      btn.disabled = false;
    }
  }

  async function saveProfileEditor() {
    const name = $('pf-name').value.trim();
    if (!name) {
      showToast('请输入方案名称', 'err');
      $('pf-name').focus();
      return;
    }
    const patterns = $('pf-patterns')
      .value.split(/[,，\n]/)
      .map((s) => s.trim())
      .filter(Boolean);

    try {
      if (state.profileEditorMode === 'create') {
        const slug = `pf-${Date.now().toString(36)}`;
        const base = state.config.profiles.find((p) => p.is_default) || state.config.profiles[0];
        const clonedBindings = base ? JSON.parse(JSON.stringify(base.bindings || {})) : {};
        const res = await api('/api/profiles', {
          method: 'POST',
          body: {
            id: slug,
            name,
            description: '',
            is_default: false,
            app_id_patterns: patterns,
            bindings: clonedBindings,
          },
        });
        state.config = res.config;
        state.selectedProfileId = slug;
        showToast(`已创建方案「${name}」`, 'ok');
      } else {
        const pf = getSelectedProfile();
        if (!pf) return;
        const updated = {
          ...pf,
          name,
          app_id_patterns: pf.is_default ? [] : patterns,
        };
        const res = await api(`/api/profiles/${encodeURIComponent(pf.id)}`, {
          method: 'PUT',
          body: updated,
        });
        state.config = res.config;
        showToast('方案已更新', 'ok');
      }
      closeProfileEditor();
      renderProfileSwitcher();
      renderButtonEditor();
      updateRemoteTooltips();
      renderRemoteHoverHint();
    } catch (e) {
      showToast(e.message, 'err');
    }
  }

  async function handleDeleteProfile() {
    const pf = getSelectedProfile();
    if (!pf || pf.is_default) return;
    const btn = $('btn-delete-profile');
    if (!state.deleteArmed) {
      state.deleteArmed = true;
      btn.textContent = '确认删除？';
      return;
    }
    try {
      const res = await api(`/api/profiles/${encodeURIComponent(pf.id)}`, { method: 'DELETE' });
      state.config = res.config;
      state.selectedProfileId = state.config.profiles[0]?.id || 'default';
      closeProfileEditor();
      renderProfileSwitcher();
      renderButtonEditor();
      updateRemoteTooltips();
      renderRemoteHoverHint();
      showToast('方案已删除', 'ok');
    } catch (e) {
      showToast(e.message, 'err');
    }
  }

  // ---------- Capture Mode (Single-Shot Rebind) ----------
  async function setCaptureMode(enabled) {
    try {
      await api('/api/capture', { method: 'POST', body: { enabled } });
      state.captureArmed = enabled;
      renderCaptureUi();
    } catch (e) {
      showToast(e.message, 'err');
    }
  }

  async function onKeyCaptured(ev) {
    if (!state.captureArmed || ev.value !== 1) return;
    const targetBtn = state.selectedButtonId;
    try {
      const res = await api('/api/capture/bind', {
        method: 'POST',
        body: { code: ev.code, button_id: targetBtn },
      });
      state.config = res.config;
      await setCaptureMode(false);
      renderButtonEditor();
      flashBadge('save-badge', `已重绑 (${ev.code})`);
      showToast(`已将键码 ${ev.code} 绑定到「${getButtonLabel(targetBtn)}」`, 'ok');
    } catch (e) {
      showToast(e.message, 'err');
    }
  }

  // ---------- Bluetooth Modal ----------
  async function openBtModal() {
    state.btModalOpen = true;
    $('bt-modal').classList.remove('is-hidden');
    renderTopbar();
    renderPermissionsStrip();
    loadBluetoothDevices();
    // Respect TTL on open (non-forced refresh)
    api('/api/diagnostics/refresh', { method: 'POST', body: { force: false } })
      .then((res) => {
        if (state.status) {
          state.status.permissions = res.permissions;
          state.status.wetypex = res.wetypex;
          renderPermissionsStrip();
          renderVoiceCard();
        }
      })
      .catch(() => {});
  }

  function closeBtModal() {
    state.btModalOpen = false;
    $('bt-modal').classList.add('is-hidden');
    renderTopbar();
  }

  async function loadBluetoothDevices() {
    const listEl = $('bt-device-list');
    try {
      const res = await api('/api/bluetooth/devices');
      state.btScanning = Boolean(res.scanning);
      updateScanButton();
      renderBluetoothList(res.devices || []);
    } catch (e) {
      listEl.innerHTML = `<div class="bt-empty">${e.message}</div>`;
    }
  }

  function updateScanButton() {
    const btn = $('btn-bt-scan');
    btn.textContent = state.btScanning ? '停止扫描' : '扫描 20s';
    btn.classList.toggle('is-active', state.btScanning);
    renderTopbar();
  }

  function renderBluetoothList(devices) {
    const listEl = $('bt-device-list');
    listEl.innerHTML = '';
    if (!devices.length) {
      listEl.innerHTML = '<div class="bt-empty">未发现设备，可点击「扫描 20s」并长按遥控器 返回+主页 键</div>';
      return;
    }

    for (const dev of devices) {
      const row = document.createElement('div');
      row.className = 'bt-row';

      const info = document.createElement('div');
      info.className = 'bt-info';

      const name = document.createElement('div');
      name.className = 'bt-name';
      name.textContent = dev.name || dev.alias || dev.address;

      const metaParts = [dev.address];
      if (typeof dev.battery === 'number') metaParts.push(`${dev.battery}%`);
      if (typeof dev.rssi === 'number') metaParts.push(`${dev.rssi} dBm`);
      if (dev.is_atvv) metaParts.push('ATVV');

      const meta = document.createElement('div');
      meta.className = 'bt-meta';
      meta.textContent = metaParts.join(' · ');

      info.appendChild(name);
      info.appendChild(meta);
      row.appendChild(info);

      if (dev.connected) {
        const pill = document.createElement('span');
        pill.className = 'bt-connected-pill';
        pill.textContent = '已连接';
        row.appendChild(pill);
      } else {
        const btn = document.createElement('button');
        btn.type = 'button';
        btn.className = 'neu-btn neu-btn--sm neu-btn--accent';
        btn.textContent = dev.paired ? '连接' : '配对';
        btn.addEventListener('click', async () => {
          btn.disabled = true;
          btn.textContent = '连接中…';
          try {
            await api('/api/bluetooth/pair', {
              method: 'POST',
              body: { address: dev.address, save_as_default: true },
            });
            showToast(`已连接 ${dev.name || dev.address}`, 'ok');
            await Promise.all([loadBluetoothDevices(), fetchStatus()]);
          } catch (e) {
            showToast(e.message, 'err');
            btn.disabled = false;
            btn.textContent = dev.paired ? '连接' : '配对';
          }
        });
        row.appendChild(btn);
      }

      listEl.appendChild(row);
    }
  }

  // ---------- Live SSE Events ----------
  function connectSse() {
    if (state.sse) {
      state.sse.close();
      state.sse = null;
    }
    const es = new EventSource('/api/events');
    state.sse = es;

    es.onmessage = (ev) => {
      let msg;
      try {
        msg = JSON.parse(ev.data);
      } catch {
        return;
      }

      switch (msg.event) {
        case 'button_activity': {
          const { button_id, pressed } = msg.data || {};
          const keyEl = document.querySelector(`.rkey[data-btn="${CSS.escape(button_id || '')}"]`);
          if (keyEl) {
            keyEl.classList.toggle('is-physical-pressed', Boolean(pressed));
          }
          break;
        }
        case 'audio_level': {
          const { rms = 0, peak = 0, streaming = false } = msg.data || {};
          const pct = streaming ? Math.min(100, Math.round(Math.max(rms * 240, peak * 110))) : 0;
          const fill = $('voice-level-fill');
          if (fill) fill.style.width = `${pct}%`;
          break;
        }
        case 'niri_changed': {
          if (state.status) {
            state.status.niri = msg.data;
            renderProfileSwitcher();
          }
          break;
        }
        case 'key_captured': {
          onKeyCaptured(msg.data);
          break;
        }
        case 'bluetooth_updated': {
          if (state.btModalOpen) {
            clearTimeout(state.btFetchTimer);
            state.btFetchTimer = setTimeout(loadBluetoothDevices, 250);
          }
          break;
        }
        case 'status_changed': {
          clearTimeout(state.statusFetchTimer);
          state.statusFetchTimer = setTimeout(fetchStatus, 220);
          break;
        }
        default:
          break;
      }
    };

    es.onerror = () => {
      es.close();
      state.sse = null;
      setTimeout(connectSse, 3000);
    };
  }

  // ---------- Data Fetching ----------
  async function fetchStatus() {
    try {
      const res = await api('/api/status');
      state.status = res;
      state.btScanning = Boolean(res.bluetooth_scanning);
      state.captureArmed = Boolean(res.capture_mode);
      renderTopbar();
      renderProfileSwitcher();
      renderVoiceCard();
      renderCaptureUi();
      if (state.btModalOpen) {
        renderPermissionsStrip();
        updateScanButton();
      }
    } catch {
      // Transient reload/restart handled quietly
    }
  }

  async function init() {
    try {
      const [statusRes, cfgRes] = await Promise.all([api('/api/status'), api('/api/config')]);
      state.status = statusRes;
      state.config = cfgRes.config;
      state.btScanning = Boolean(statusRes.bluetooth_scanning);
      state.captureArmed = Boolean(statusRes.capture_mode);

      const liveId = statusRes.niri?.active_profile_id;
      if (liveId && state.config.profiles.some((p) => p.id === liveId)) {
        state.selectedProfileId = liveId;
      }

      renderTopbar();
      renderProfileSwitcher();
      renderRemoteSelection();
      renderButtonEditor();
      updateRemoteTooltips();
      renderRemoteHoverHint();
      renderVoiceCard();
      connectSse();
    } catch (e) {
      showToast(`连接守护进程失败：${e.message}`, 'err');
    }
  }

  // ---------- Event Wiring ----------
  function wireEvents() {
    populateNiriPresetSelects();

    // 1:1 G9N9N button clicks & hover hints
    document.querySelectorAll('.rkey[data-btn]').forEach((el) => {
      el.addEventListener('click', () => {
        if (state.recordingSlot) stopKeyRecording(true);
        state.selectedButtonId = el.dataset.btn;
        if (state.profileEditorMode) closeProfileEditor();
        renderRemoteSelection();
        renderButtonEditor();
      });
      el.addEventListener('mouseenter', () => {
        state.hoveredButtonId = el.dataset.btn;
        renderRemoteHoverHint();
      });
      el.addEventListener('mouseleave', () => {
        state.hoveredButtonId = null;
        renderRemoteHoverHint();
      });
      el.addEventListener('focus', () => {
        state.hoveredButtonId = el.dataset.btn;
        renderRemoteHoverHint();
      });
      el.addEventListener('blur', () => {
        if (state.hoveredButtonId === el.dataset.btn) {
          state.hoveredButtonId = null;
          renderRemoteHoverHint();
        }
      });
    });

    // Track last active slot ('short' | 'long') when interacting with binding rows
    document.querySelectorAll('.binding-row[data-slot]').forEach((row) => {
      row.addEventListener('focusin', () => {
        state.activeSlot = row.dataset.slot;
      });
      row.addEventListener('mousedown', () => {
        state.activeSlot = row.dataset.slot;
      });
    });

    // Short / Long press controls
    ['short', 'long'].forEach((prefix) => {
      $(`${prefix}-type`).addEventListener('change', () => {
        if (state.recordingSlot === prefix) stopKeyRecording(true);
        state.activeSlot = prefix;
        const type = $(`${prefix}-type`).value;
        const textWrap = $(`${prefix}-text-wrap`);
        const valEl = $(`${prefix}-value`);
        const recBtn = $(`${prefix}-record-btn`);
        const niriWrap = $(`${prefix}-niri-wrap`);
        const voiceEl = $(`${prefix}-voice-mode`);

        textWrap.classList.add('is-hidden');
        recBtn.classList.add('is-hidden');
        niriWrap.classList.add('is-hidden');
        voiceEl.classList.add('is-hidden');
        valEl.disabled = false;

        if (type === 'none') {
          valEl.value = '';
          commitCurrentBinding(true);
        } else if (type === 'voice_input') {
          voiceEl.classList.remove('is-hidden');
          commitCurrentBinding(true);
        } else if (type === 'niri') {
          niriWrap.classList.remove('is-hidden');
          const cmdInput = $(`${prefix}-niri-cmd`);
          if (!cmdInput.value.trim()) {
            syncNiriSelectToCmd(prefix, NIRI_PRESETS[0].command);
          } else {
            syncNiriSelectToCmd(prefix, cmdInput.value);
          }
          commitCurrentBinding(true);
        } else {
          textWrap.classList.remove('is-hidden');
          if (type === 'shortcut') recBtn.classList.remove('is-hidden');
          valEl.placeholder = ACTION_PLACEHOLDERS[type] || '';
          valEl.focus();
          if (valEl.value.trim()) commitCurrentBinding(true);
        }
      });

      $(`${prefix}-value`).addEventListener('input', () => {
        if (state.recordingSlot === prefix) return;
        commitCurrentBinding(false);
      });

      $(`${prefix}-record-btn`).addEventListener('click', () => {
        startKeyRecording(prefix);
      });

      $(`${prefix}-niri-preset`).addEventListener('change', () => {
        const chosen = $(`${prefix}-niri-preset`).value;
        const cmdInput = $(`${prefix}-niri-cmd`);
        if (chosen === '__custom__') {
          cmdInput.focus();
          cmdInput.select();
          return;
        }
        cmdInput.value = chosen;
        commitCurrentBinding(true);
      });

      $(`${prefix}-niri-cmd`).addEventListener('input', () => {
        const val = $(`${prefix}-niri-cmd`).value.trim();
        const sel = $(`${prefix}-niri-preset`);
        sel.value = NIRI_LABEL_MAP[val] ? val : '__custom__';
        commitCurrentBinding(false);
      });

      $(`${prefix}-voice-mode`).addEventListener('change', () => {
        commitCurrentBinding(true);
      });
    });

    // Reference sheet modal triggers
    $('btn-open-ref').addEventListener('click', () => openRefModal());
    $('btn-close-ref').addEventListener('click', closeRefModal);
    $('ref-modal').addEventListener('click', (e) => {
      if (e.target === $('ref-modal')) closeRefModal();
    });
    document.querySelectorAll('.seg-btn[data-ref-slot]').forEach((btn) => {
      btn.addEventListener('click', () => {
        state.activeSlot = btn.dataset.refSlot;
        renderRefTargetToggle();
      });
    });

    // Capture keycode button
    $('btn-capture-key').addEventListener('click', () => {
      if (state.recordingSlot) stopKeyRecording(true);
      setCaptureMode(!state.captureArmed);
    });

    // Test button action
    $('btn-test-key').addEventListener('click', async () => {
      if (state.recordingSlot) stopKeyRecording(true);
      const btn = $('btn-test-key');
      const profile = getSelectedProfile();
      if (!profile) return;
      const action = readActionControls('short');
      btn.disabled = true;
      try {
        await api('/api/actions/test', {
          method: 'POST',
          body: {
            profile_id: profile.id,
            button_id: state.selectedButtonId,
            trigger: 'short_press',
            action,
          },
        });
        flashBadge('save-badge', '已触发');
      } catch (e) {
        flashBadge('save-badge', e.message, true);
      } finally {
        btn.disabled = false;
      }
    });

    // Profile editor triggers
    $('btn-edit-profile').addEventListener('click', () => {
      if (state.profileEditorMode === 'edit') {
        closeProfileEditor();
      } else {
        openProfileEditor('edit');
      }
    });
    $('btn-add-profile').addEventListener('click', () => {
      if (state.profileEditorMode === 'create') {
        closeProfileEditor();
      } else {
        openProfileEditor('create');
      }
    });
    $('btn-close-profile-editor').addEventListener('click', closeProfileEditor);
    $('btn-save-profile').addEventListener('click', saveProfileEditor);
    $('btn-delete-profile').addEventListener('click', handleDeleteProfile);
    $('btn-reset-defaults').addEventListener('click', handleResetDefaultProfiles);

    // Voice Card: Bind WeTypeX Mic Soft Toggle
    $('toggle-bind-mic').addEventListener('click', async () => {
      const toggle = $('toggle-bind-mic');
      const currentlyBound = toggle.getAttribute('aria-checked') === 'true';
      toggle.disabled = true;
      try {
        const endpoint = currentlyBound ? '/api/wetypex/restore-mic' : '/api/wetypex/bind-mic';
        const res = await api(endpoint, { method: 'POST' });
        if (state.status) {
          state.status.wetypex = res.wetypex;
        }
        renderVoiceCard();
        flashBadge('voice-badge', currentlyBound ? '已恢复原麦' : '已绑定虚拟麦');
      } catch (e) {
        flashBadge('voice-badge', e.message, true);
        showToast(e.message, 'err');
      } finally {
        toggle.disabled = false;
      }
    });

    // Voice Card: Trigger Mode Segmented Toggle
    document.querySelectorAll('.seg-btn[data-voice-mode]').forEach((btn) => {
      btn.addEventListener('click', () => {
        if (!state.config) return;
        const mode = btn.dataset.voiceMode;
        if (state.config.voice.mode === mode) return;
        state.config.voice.mode = mode;
        renderVoiceCard();
        persistConfig('voice-badge');
      });
    });

    // Voice Card: Gain Slider
    $('voice-gain').addEventListener('input', (e) => {
      const val = parseFloat(e.target.value);
      updateGainTrackFill(e.target, val);
      $('voice-gain-val').textContent = `${val.toFixed(1)}×`;
      if (!state.config) return;
      state.config.voice.audio_gain = val;
      clearTimeout(state.gainTimer);
      state.gainTimer = setTimeout(() => persistConfig('voice-badge'), 260);
    });

    // Voice Card: 3s Mic Test & Inline Playback
    $('btn-test-mic').addEventListener('click', async () => {
      const btn = $('btn-test-mic');
      const labelEl = btn.querySelector('.btn-label');
      const playBtn = $('btn-play-test');
      btn.disabled = true;
      btn.classList.add('is-recording');
      if (labelEl) {
        labelEl.textContent = '录音中…';
      } else {
        btn.textContent = '录音中…';
      }
      try {
        const res = await api('/api/audio/test-record', {
          method: 'POST',
          body: { duration_secs: 3 },
        });
        const raw = atob(res.wav_base64);
        const bytes = new Uint8Array(raw.length);
        for (let i = 0; i < raw.length; i += 1) {
          bytes[i] = raw.charCodeAt(i);
        }
        const blob = new Blob([bytes], { type: 'audio/wav' });
        if (state.testAudioUrl) URL.revokeObjectURL(state.testAudioUrl);
        state.testAudioUrl = URL.createObjectURL(blob);
        state.testAudioEl = new Audio(state.testAudioUrl);
        playBtn.classList.remove('is-hidden');
        flashBadge('voice-badge', res.peak > 0.02 ? '录麦正常' : '音量较低');
      } catch (e) {
        flashBadge('voice-badge', e.message, true);
      } finally {
        btn.disabled = false;
        btn.classList.remove('is-recording');
        if (labelEl) {
          labelEl.textContent = '测麦 3s';
        } else {
          btn.textContent = '测麦 3s';
        }
      }
    });

    $('btn-play-test').addEventListener('click', () => {
      if (!state.testAudioEl) return;
      state.testAudioEl.currentTime = 0;
      state.testAudioEl.play().catch(() => {});
    });

    // Bluetooth Modal
    $('btn-open-bt').addEventListener('click', openBtModal);
    $('btn-close-bt').addEventListener('click', closeBtModal);
    $('bt-modal').addEventListener('click', (e) => {
      if (e.target === $('bt-modal')) closeBtModal();
    });

    $('btn-bt-scan').addEventListener('click', async () => {
      const action = state.btScanning ? 'stop' : 'start';
      try {
        await api('/api/bluetooth/scan', {
          method: 'POST',
          body: { action, duration_secs: 20 },
        });
        state.btScanning = action === 'start';
        updateScanButton();
        if (action === 'start') {
          showToast('正在扫描蓝牙设备 (20s)', 'ok');
          setTimeout(loadBluetoothDevices, 1200);
        }
      } catch (e) {
        showToast(e.message, 'err');
      }
    });

    $('btn-bt-reconnect').addEventListener('click', async () => {
      try {
        await api('/api/bluetooth/reconnect', { method: 'POST' });
        showToast('已触发重连', 'ok');
      } catch (e) {
        showToast(e.message, 'err');
      }
    });

    $('btn-refresh-diag').addEventListener('click', async () => {
      try {
        const res = await api('/api/diagnostics/refresh', {
          method: 'POST',
          body: { force: true },
        });
        if (state.status) {
          state.status.permissions = res.permissions;
          state.status.wetypex = res.wetypex;
          renderPermissionsStrip();
          renderVoiceCard();
        }
        await loadBluetoothDevices();
        showToast('已刷新状态', 'ok');
      } catch (e) {
        showToast(e.message, 'err');
      }
    });

    // Global keydown: shortcut recorder (capture phase) + Escape modal/capture closer
    document.addEventListener(
      'keydown',
      (e) => {
        if (handleRecordKeydown(e)) return;
        if (e.key === 'Escape') {
          if (state.refModalOpen) {
            closeRefModal();
          } else if (state.btModalOpen) {
            closeBtModal();
          } else if (state.captureArmed) {
            setCaptureMode(false);
          }
        }
      },
      true,
    );
  }

  wireEvents();
  init();
})();
