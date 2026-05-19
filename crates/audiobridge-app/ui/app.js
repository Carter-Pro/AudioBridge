const { invoke } = window.__TAURI__.core;

// DOM elements
const modeSelect = document.getElementById('mode-select');
const serverConfig = document.getElementById('server-config');
const clientConfig = document.getElementById('client-config');
const btnServer = document.getElementById('btn-server');
const btnClient = document.getElementById('btn-client');
const btnStartServer = document.getElementById('btn-start-server');
const btnStopServer = document.getElementById('btn-stop-server');
const btnStartClient = document.getElementById('btn-start-client');
const btnStopClient = document.getElementById('btn-stop-client');
const serverStatus = document.getElementById('server-status');
const clientStatus = document.getElementById('client-status');

let currentMode = null;

function showConfig(mode) {
  currentMode = mode;
  modeSelect.classList.add('hidden');
  btnServer.classList.toggle('active', mode === 'server');
  btnClient.classList.toggle('active', mode === 'client');

  if (mode === 'server') {
    serverConfig.classList.remove('hidden');
    clientConfig.classList.add('hidden');
  } else {
    clientConfig.classList.remove('hidden');
    serverConfig.classList.add('hidden');
  }
}

function backToModeSelect() {
  currentMode = null;
  modeSelect.classList.remove('hidden');
  serverConfig.classList.add('hidden');
  clientConfig.classList.add('hidden');
  btnServer.classList.remove('active');
  btnClient.classList.remove('active');
}

function setStatus(el, msg, type) {
  el.textContent = msg;
  el.className = 'status ' + (type || '');
}

// Mode selection
btnServer.addEventListener('click', () => showConfig('server'));
btnClient.addEventListener('click', () => showConfig('client'));

// Back via header click
document.querySelector('header').addEventListener('dblclick', backToModeSelect);

// Server start
btnStartServer.addEventListener('click', async () => {
  const config = {
    listenAddr: document.getElementById('server-listen-addr').value,
    tcpPort: parseInt(document.getElementById('server-tcp-port').value),
    udpPortBase: parseInt(document.getElementById('server-udp-port').value),
    virtualMic: document.getElementById('virtual-mic').value,
  };

  setStatus(serverStatus, 'Starting server...', '');
  try {
    await invoke('start_server', { config });
    setStatus(serverStatus, 'Server running', 'connected');
    btnStartServer.classList.add('hidden');
    btnStopServer.classList.remove('hidden');
  } catch (e) {
    setStatus(serverStatus, 'Error: ' + e, 'error');
  }
});

// Server stop
btnStopServer.addEventListener('click', async () => {
  try {
    await invoke('stop_server');
    setStatus(serverStatus, 'Server stopped', '');
  } catch (e) {
    setStatus(serverStatus, 'Error: ' + e, 'error');
  }
  btnStartServer.classList.remove('hidden');
  btnStopServer.classList.add('hidden');
});

// Client connect
btnStartClient.addEventListener('click', async () => {
  const config = {
    serverAddr: document.getElementById('client-server-addr').value,
    tcpPort: parseInt(document.getElementById('client-tcp-port').value),
    micDevice: document.getElementById('mic-device').value,
  };

  setStatus(clientStatus, 'Connecting...', '');
  try {
    await invoke('start_client', { config });
    setStatus(clientStatus, 'Connected', 'connected');
    btnStartClient.classList.add('hidden');
    btnStopClient.classList.remove('hidden');
  } catch (e) {
    setStatus(clientStatus, 'Error: ' + e, 'error');
  }
});

// Client disconnect
btnStopClient.addEventListener('click', async () => {
  try {
    await invoke('stop_client');
    setStatus(clientStatus, 'Disconnected', '');
  } catch (e) {
    setStatus(clientStatus, 'Error: ' + e, 'error');
  }
  btnStartClient.classList.remove('hidden');
  btnStopClient.classList.add('hidden');
});
