window.__TAURI__.event.listen('toast', ({ payload }) => { document.getElementById('toast').textContent = payload; });
