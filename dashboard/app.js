/**
 * DragonTrace dashboard — /api/v1 transport.
 * Local ESP mode and GitHub Pages mode share this UI.
 * Never invents live metrics when disconnected.
 * DOM updates use textContent / createElement (no untrusted innerHTML).
 */

const state = {
  mode: 'local',
  origin: '',
  token: '',
  connection: 'disconnected',
  stream: null,
  reconnectTimer: null,
  reconnectAttempt: 0,
};

const $ = (id) => document.getElementById(id);

function setBadge(conn) {
  state.connection = conn;
  const el = $('connBadge');
  el.className = `badge ${conn}`;
  el.textContent = conn.charAt(0).toUpperCase() + conn.slice(1);
}

function showError(msg) {
  const el = $('error');
  if (!msg) {
    el.classList.add('hidden');
    el.textContent = '';
    return;
  }
  el.textContent = String(msg);
  el.classList.remove('hidden');
}

function clearMetrics() {
  ['uptime', 'wifi', 'total', 'bands', 'journal', 'sync'].forEach((id) => {
    $(id).textContent = '—';
  });
  const nodes = $('nodes');
  nodes.textContent = '';
  nodes.appendChild(document.createTextNode('No data'));
}

function el(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text != null) node.textContent = String(text);
  return node;
}

function renderStatus(s) {
  if (!s || typeof s !== 'object') {
    clearMetrics();
    return;
  }
  $('uptime').textContent = `${Number(s.uptime_secs) || 0}s`;
  $('wifi').textContent = s.wifi_connected ? 'Connected' : 'Down';
  $('total').textContent = String(Number(s.total_encounters) || 0);
  $('bands').textContent = `${Number(s.near_count) || 0} / ${Number(s.immediate_count) || 0}`;
  $('journal').textContent = s.journal_integrity_ok ? 'OK' : 'FAIL';
  $('sync').textContent = s.sync_ok ? 'OK' : 'Down';

  const container = $('nodes');
  container.textContent = '';
  const nodes = Array.isArray(s.nodes) ? s.nodes : [];
  if (!nodes.length) {
    container.appendChild(document.createTextNode('No nodes reported'));
    return;
  }
  nodes.forEach((n) => {
    const card = el('div', 'node');
    const title = el(
      'div',
      null,
      `${n.role || '?'} · ${n.platform || '?'} · ${n.online ? 'online' : 'offline'}`
    );
    const meta1 = el(
      'div',
      'meta',
      `${n.node_id_short || '—'} · fw ${n.firmware_version || '—'} · journal ${n.journal_len ?? 0}/${n.journal_capacity ?? 0}`
    );
    const meta2 = el(
      'div',
      'meta',
      `BLE adv ${n.ble_advertise_ok ? 'ok' : 'down'} · scan ${n.ble_scan_ok ? 'ok' : 'down'}`
    );
    card.appendChild(title);
    card.appendChild(meta1);
    card.appendChild(meta2);
    container.appendChild(card);
  });
}

function headers() {
  const h = { Accept: 'application/json' };
  if (state.token) h.Authorization = `Bearer ${state.token}`;
  return h;
}

function isPagesHttpsToHttp(origin) {
  try {
    const u = new URL(origin);
    return location.protocol === 'https:' && u.protocol === 'http:';
  } catch {
    return false;
  }
}

function validateOrigin(origin) {
  if (!origin || typeof origin !== 'string') return 'Gateway origin required';
  let u;
  try {
    u = new URL(origin);
  } catch {
    return 'Invalid gateway URL';
  }
  if (u.protocol !== 'http:' && u.protocol !== 'https:') {
    return 'Gateway URL must be http or https';
  }
  if (state.mode === 'pages' && isPagesHttpsToHttp(origin)) {
    return 'Mixed content blocked: HTTPS Pages cannot fetch HTTP gateway. Use local mode on LAN or an HTTPS proxy/VPN.';
  }
  return null;
}

async function apiGet(path) {
  const err = validateOrigin(state.origin);
  if (err) throw new Error(err);
  const res = await fetch(`${state.origin.replace(/\/$/, '')}${path}`, {
    headers: headers(),
    mode: 'cors',
    cache: 'no-store',
  });
  if (res.status === 401) throw new Error('Unauthorized — pair or set session token');
  if (res.status === 503) throw new Error('Gateway metrics unavailable');
  if (!res.ok) throw new Error(`HTTP ${res.status}`);
  return res.json();
}

function closeStream() {
  if (state.reconnectTimer) {
    clearTimeout(state.reconnectTimer);
    state.reconnectTimer = null;
  }
  if (state.stream) {
    try {
      state.stream.onclose = null;
      state.stream.close();
    } catch (_) {}
    state.stream = null;
  }
}

function scheduleReconnect() {
  if (state.connection !== 'connected' && state.connection !== 'pairing') return;
  const delay = Math.min(15000, 1000 * Math.pow(2, state.reconnectAttempt));
  state.reconnectAttempt += 1;
  state.reconnectTimer = setTimeout(() => {
    openStream();
  }, delay);
}

function openStream() {
  closeStream();
  if (!state.origin || !state.token) return;
  if (validateOrigin(state.origin)) return;
  const base = state.origin.replace(/\/$/, '');
  const wsOrigin = base.replace(/^http/, 'ws');
  let ws;
  try {
    // Never put session tokens in the URL (query leakage via logs/referrers).
    ws = new WebSocket(`${wsOrigin}/api/v1/stream`);
  } catch (e) {
    showError(`WebSocket: ${e.message || e}`);
    return;
  }
  state.stream = ws;
  ws.onopen = () => {
    state.reconnectAttempt = 0;
    try {
      ws.send(JSON.stringify({ type: 'auth', token: state.token }));
    } catch (e) {
      showError(`WebSocket auth: ${e.message || e}`);
    }
  };
  ws.onmessage = (ev) => {
    try {
      const data = JSON.parse(ev.data);
      renderStatus(data);
      setBadge('connected');
    } catch (_) {}
  };
  ws.onerror = () => {
    showError('WebSocket stream error');
  };
  ws.onclose = () => {
    if (state.connection === 'connected') {
      setBadge('disconnected');
      scheduleReconnect();
    }
  };
}

async function connect() {
  showError('');
  state.mode = $('mode').value;
  state.origin = $('origin').value.trim();
  state.token = $('token').value.trim();
  $('pagesWarning').classList.toggle('hidden', state.mode !== 'pages');

  const err = validateOrigin(state.origin);
  if (err) {
    showError(err);
    setBadge('disconnected');
    clearMetrics();
    return;
  }

  try {
    const status = await apiGet('/api/v1/status');
    const conn =
      status.connection === 'connected' || status.connection === 'pairing'
        ? status.connection
        : 'connected';
    setBadge(conn);
    renderStatus(status);
    if (state.token) {
      try {
        const metrics = await apiGet('/api/v1/metrics');
        renderStatus(metrics);
        const nodes = await apiGet('/api/v1/nodes');
        if (Array.isArray(nodes)) {
          metrics.nodes = nodes;
          renderStatus(metrics);
        }
      } catch (e) {
        showError(String(e.message || e));
      }
    }
    openStream();
  } catch (e) {
    setBadge('disconnected');
    clearMetrics();
    showError(String(e.message || e));
  }
}

function disconnect() {
  closeStream();
  state.reconnectAttempt = 0;
  setBadge('disconnected');
  clearMetrics();
  showError('');
}

async function pair() {
  showError('');
  state.mode = $('mode').value;
  state.origin = $('origin').value.trim();
  const err = validateOrigin(state.origin);
  if (err) {
    showError(err);
    return;
  }
  setBadge('pairing');
  try {
    try {
      await fetch(`${state.origin.replace(/\/$/, '')}/api/v1/pair/begin`, {
        method: 'POST',
        headers: { Accept: 'application/json' },
        mode: 'cors',
      });
    } catch (_) {}
    const code = window.prompt('Enter one-time pairing code shown by the S3 gateway:');
    if (!code) {
      setBadge('disconnected');
      return;
    }
    const res = await fetch(`${state.origin.replace(/\/$/, '')}/api/v1/pair/complete`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', Accept: 'application/json' },
      body: JSON.stringify({ code: String(code).trim() }),
      mode: 'cors',
    });
    if (!res.ok) throw new Error(`Pairing failed (${res.status})`);
    const body = await res.json();
    if (!body.token) throw new Error('No session token returned');
    $('token').value = body.token;
    state.token = body.token;
    await connect();
  } catch (e) {
    setBadge('disconnected');
    showError(String(e.message || e));
  }
}

function init() {
  $('mode').addEventListener('change', () => {
    $('pagesWarning').classList.toggle('hidden', $('mode').value !== 'pages');
  });
  $('btnConnect').addEventListener('click', connect);
  $('btnDisconnect').addEventListener('click', disconnect);
  $('btnPair').addEventListener('click', pair);
  clearMetrics();
  setBadge('disconnected');
}

if (document.readyState === 'loading') {
  document.addEventListener('DOMContentLoaded', init);
} else {
  init();
}

export { validateOrigin, isPagesHttpsToHttp, clearMetrics, renderStatus };
