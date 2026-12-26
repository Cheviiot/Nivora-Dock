/* Очаг web centre — no framework, no external requests. */
const $ = (sel, root = document) => root.querySelector(sel);
const $$ = (sel, root = document) => [...root.querySelectorAll(sel)];

const CATEGORIES = {
  decision: 'решение',
  bug: 'ошибка',
  pattern: 'приём',
  learning: 'факт',
  context: 'контекст',
  playbook: 'инструкция',
  known_fix: 'исправление',
  constraint: 'правило',
  project_state: 'состояние',
  active_work: 'в работе',
  summary: 'итог архива',
};
const ARCHIVE_KINDS = {
  summary: 'свёрнуто в итог',
  duplicate: 'объединено с дублем',
  superseded: 'заменено новой записью',
  manual: 'вручную в архив',
  invalidated: 'итог утратил полноту',
};
const STATUS_TITLE = {
  memory: 'Память',
  archive: 'Архив памяти',
  board: 'Доска агентов',
  projects: 'Проекты',
  rules: 'Правила',
  apps: 'Приложения',
  forgejo: 'Forgejo',
  connect: 'Подключение',
  access: 'Машины и доступ',
  tidy: 'Порядок в памяти',
  feed: 'Лента событий',
};
const ACTIONS = {
  update: 'обновление',
  edit: 'правка',
  archive: 'архив',
  restore: 'восстановление',
  delete: 'удаление',
};

const state = {
  token: localStorage.getItem('ochag-token') || '',
  autoAuth: false,
  me: null,
  view: 'memory',
  query: '',
  filters: { project: '', category: '', status: 'active' },
  projects: null,
  board: null,
  apps: null,
  rules: null,
  forgejoOrgs: [],
  forgejoRepo: null,
  selectedRule: null,
  detailMemoryId: null,
  detailProject: null,
  detailCloseTimer: null,
  eventAbort: null,
  feedStreamSeq: 0,
  feedRefreshTimer: null,
};

const esc = (value) =>
  String(value ?? '').replace(/[&<>"']/g, (c) => ({
    '&': '&amp;',
    '<': '&lt;',
    '>': '&gt;',
    '"': '&quot;',
    "'": '&#39;',
  })[c]);

const catLabel = (c) => CATEGORIES[c] || c || 'запись';
const catClass = (c) => `cat-${String(c || '').replace(/[^a-z_]/g, '') || 'context'}`;
const toolName = (tool) =>
  ({ codex: 'Codex', opencode: 'OpenCode', claude: 'Claude', cursor: 'Cursor', mcp: 'MCP' })[tool] || tool || 'агент';

function rich(text) {
  return esc(text)
    .replace(/`([^`\n]+)`/g, '<code>$1</code>')
    .replace(/\*\*([^*\n]+)\*\*/g, '<strong>$1</strong>');
}

function when(iso) {
  if (!iso) return '—';
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return String(iso).slice(0, 16).replace('T', ' ');
  return date.toLocaleString('ru-RU', { day: '2-digit', month: 'short', hour: '2-digit', minute: '2-digit' });
}

function agoUnix(ts) {
  if (!ts) return '—';
  const seconds = Math.max(0, Date.now() / 1000 - ts);
  if (seconds < 60) return 'только что';
  if (seconds < 3600) return `${Math.floor(seconds / 60)} мин назад`;
  if (seconds < 86400) return `${Math.floor(seconds / 3600)} ч назад`;
  return `${Math.floor(seconds / 86400)} дн назад`;
}

function plural(n, one, few, many) {
  const m10 = n % 10;
  const m100 = n % 100;
  if (m10 === 1 && m100 !== 11) return one;
  if (m10 >= 2 && m10 <= 4 && (m100 < 12 || m100 > 14)) return few;
  return many;
}

const stagger = (index = 0) => ` style="--i:${Math.min(Math.max(index, 0), 12)}"`;
const reducedMotion = () => Boolean(window.matchMedia?.('(prefers-reduced-motion: reduce)').matches);

function animateCounts(root) {
  if (reducedMotion()) return;
  $$('.stat strong', root).forEach((el) => {
    const raw = el.textContent.trim();
    if (!/^\d+$/.test(raw)) return;
    const target = Number(raw);
    if (!Number.isFinite(target) || target <= 0) return;
    const started = performance.now();
    const duration = Math.min(700, 260 + target * 6);
    const tick = (now) => {
      const progress = Math.min(1, (now - started) / duration);
      const eased = 1 - Math.pow(1 - progress, 3);
      el.textContent = String(Math.round(target * eased));
      if (progress < 1) requestAnimationFrame(tick);
      else el.textContent = raw;
    };
    el.textContent = '0';
    requestAnimationFrame(tick);
  });
}

function toast(text, bad = false) {
  const el = $('#toast');
  el.textContent = text;
  el.classList.toggle('bad', bad);
  el.hidden = false;
  el.classList.remove('show');
  void el.offsetWidth;
  el.classList.add('show');
  clearTimeout(toast.timer);
  toast.timer = setTimeout(() => {
    el.hidden = true;
    el.classList.remove('show');
  }, 3600);
}

function setLive(kind, text) {
  const live = $('#live');
  live.classList.remove('ok', 'bad');
  if (kind) live.classList.add(kind);
  live.querySelector('span').textContent = text;
}

async function api(path, options = {}) {
  const opts = { ...options };
  const headers = { ...(opts.headers || {}) };
  if (state.token) headers.Authorization = `Bearer ${state.token}`;
  if (opts.body !== undefined && typeof opts.body !== 'string') {
    headers['Content-Type'] = 'application/json';
    opts.body = JSON.stringify(opts.body);
  }
  opts.headers = headers;
  let response;
  try {
    response = await fetch(path, opts);
  } catch {
    setLive('bad', 'Сервер недоступен');
    throw new Error('Сервер Очага недоступен');
  }
  if (response.status === 401) {
    setLive('bad', 'Нужен токен');
    if (state.token) {
      showGate('Токен не подошёл или отозван. Введи действующий токен машины.');
    }
    throw new Error('Нужен действующий токен');
  }
  setLive('ok', 'Связь с Очагом');
  const data = await response.json().catch(() => ({}));
  if (!response.ok) {
    const error = new Error(data.error || `Ошибка ${response.status}`);
    error.data = data;
    throw error;
  }
  return data;
}

/* ---------- gate ---------- */

function showGate(note = '') {
  const gate = $('#gate');
  gate.hidden = false;
  $('#gate-note').textContent =
    note || 'Токен хранится только в этом браузере и используется для запросов к Очагу.';
}

function hideGate() {
  $('#gate').hidden = true;
}

async function enterWithToken(token) {
  state.token = token.trim();
  localStorage.setItem('ochag-token', state.token);
  await bootWorkspace();
  hideGate();
  $('#logout').hidden = false;
}

async function loadMe() {
  state.me = await api('/api/me');
  updateChrome();
}

function updateChrome() {
  const me = state.me;
  if (!me) return;
  const stats = me.stats || {};
  $('#chip-memory').textContent = `${stats.active ?? 0} активных · ${stats.projects ?? 0} ${plural(stats.projects ?? 0, 'проект', 'проекта', 'проектов')}`;
  const chipSemantic = $('#chip-semantic');
  chipSemantic.textContent = me.semantic ? 'смысловой поиск' : 'полнотекстовый поиск';
  chipSemantic.classList.toggle('ember', Boolean(me.semantic));
  const countEl = $('#nav-memory-count');
  const nextCount = stats.active ?? '';
  if (String(countEl.textContent) !== String(nextCount)) {
    countEl.textContent = nextCount;
    countEl.classList.remove('bump');
    void countEl.offsetWidth;
    countEl.classList.add('bump');
  }
  $('#side-user').textContent = `${me.machine} · Очаг ${me.version}`;
  $('#logout').hidden = state.autoAuth;
  document.title = `${STATUS_TITLE[state.view] || 'Очаг'} — Очаг`;
}

function bindGate() {
  $('#token-form').addEventListener('submit', async (event) => {
    event.preventDefault();
    const token = $('#token-input').value.trim();
    if (!token) return;
    const button = event.submitter || event.target.querySelector('button');
    button.disabled = true;
    try {
      await enterWithToken(token);
      toast('Вход выполнен');
    } catch (error) {
      state.token = '';
      localStorage.removeItem('ochag-token');
      showGate(`Не удалось войти: ${error.message}`);
    } finally {
      button.disabled = false;
    }
  });

  $('#enroll-form').addEventListener('submit', async (event) => {
    event.preventDefault();
    const machine = $('#enroll-machine').value.trim();
    if (!machine) return;
    const button = event.submitter || event.target.querySelector('button');
    button.disabled = true;
    try {
      const response = await fetch('/api/enroll', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ machine, platform: 'web' }),
      });
      const data = await response.json().catch(() => ({}));
      if (!response.ok) throw new Error(data.error || 'выдача токена недоступна');
      const box = $('#enroll-result');
      box.hidden = false;
      box.innerHTML = `
        <div><strong>Машина ${esc(data.machine)} подключена.</strong> Токен показывается один раз — скопируй его или войди сразу.</div>
        <code>${esc(data.token)}</code>
        <div class="actions"><button class="btn primary small" id="use-enrolled" type="button">Войти с этим токеном</button></div>`;
      $('#use-enrolled').addEventListener('click', () => enterWithToken(data.token).catch((e) => toast(e.message, true)));
    } catch (error) {
      const box = $('#enroll-result');
      box.hidden = false;
      box.innerHTML = `<div>Токен не выдан: ${esc(error.message)}. Если сервер в режиме code, получи токен через MCP-инструмент <code>ochag_enroll</code> с кодом.</div>`;
    } finally {
      button.disabled = false;
    }
  });
}

/* ---------- detail panel ---------- */

function openDetail(eyebrow, title, html) {
  if (state.detailCloseTimer) {
    clearTimeout(state.detailCloseTimer);
    state.detailCloseTimer = null;
  }
  const detail = $('#detail');
  const scrim = $('#scrim');
  detail.classList.remove('closing');
  scrim.classList.remove('closing');
  state.detailProject = null;
  $('#detail-eyebrow').textContent = eyebrow;
  $('#detail-title').textContent = title;
  $('#detail-body').innerHTML = html;
  detail.hidden = false;
  scrim.hidden = false;
  $('#sidebar').classList.remove('open');
}

function closeDetail() {
  state.detailMemoryId = null;
  state.detailProject = null;
  const detail = $('#detail');
  const scrim = $('#scrim');
  if (detail.hidden) {
    if (!$('#sidebar').classList.contains('open')) scrim.hidden = true;
    return;
  }
  if (reducedMotion()) {
    detail.hidden = true;
    if (!$('#sidebar').classList.contains('open')) scrim.hidden = true;
    return;
  }
  detail.classList.add('closing');
  scrim.classList.add('closing');
  if (state.detailCloseTimer) clearTimeout(state.detailCloseTimer);
  state.detailCloseTimer = setTimeout(() => {
    state.detailCloseTimer = null;
    if (!detail.classList.contains('closing')) return;
    detail.hidden = true;
    detail.classList.remove('closing');
    scrim.classList.remove('closing');
    if (!$('#sidebar').classList.contains('open')) scrim.hidden = true;
  }, 170);
}

function errorBox(message) {
  return `<div class="empty"><strong>Не получилось</strong><span>${esc(message)}</span></div>`;
}

function sectionsFromMemory(m) {
  const blocks = [];
  if (m.what) blocks.push(`<div class="block hot"><h4>Суть</h4><p>${rich(m.what)}</p></div>`);
  if (m.why) blocks.push(`<div class="block"><h4>Почему</h4><p>${rich(m.why)}</p></div>`);
  if (m.impact) blocks.push(`<div class="block"><h4>Итог</h4><p>${rich(m.impact)}</p></div>`);
  if (m.details) blocks.push(`<div class="block"><h4>Подробности</h4><div class="mem-details-text">${rich(m.details)}</div></div>`);
  return blocks.join('');
}

async function openMemory(id) {
  state.detailMemoryId = id;
  openDetail('ПАМЯТЬ', 'Загружаю…', '<div class="skeleton"></div>');
  try {
    const [memory, rev] = await Promise.all([
      api(`/api/memory/${encodeURIComponent(id)}`),
      api(`/api/memories/${encodeURIComponent(id)}/revisions`).catch(() => ({ revisions: [] })),
    ]);
    const m = memory;
    $('#detail-eyebrow').textContent = `${catLabel(m.category).toUpperCase()} · ${m.project}`;
    $('#detail-title').textContent = m.title;
    const meta = [];
    meta.push(`<span class="badge ${catClass(m.category)}">${esc(catLabel(m.category))}</span>`);
    if (m.status === 'archived') meta.push('<span class="badge cat-bug">архив</span>');
    if (m.score !== undefined) meta.push(`<span class="tag">score ${esc(m.score)}</span>`);
    meta.push(`<span class="tag">${esc(m.id.slice(0, 8))}</span>`);
    const tags = (m.tags || []).map((tag) => `<span class="tag">#${esc(tag)}</span>`).join('');
    const files = (m.related_files || []).map((file) => `<span class="tag mono">${esc(file)}</span>`).join('');
    const covers = m.extra && Array.isArray(m.extra.covers) && m.extra.covers.length
      ? `<div class="block"><h4>Сворачивает записи</h4><div class="tag-row">${m.extra.covers.map((cid) => `<button class="tag mono" type="button" style="cursor:pointer" data-memory-open="${esc(cid)}">${esc(cid.slice(0, 8))}</button>`).join('')}</div></div>`
      : '';
    const archiveTarget = m.archive_target
      ? `<button class="btn small" type="button" data-memory-open="${esc(m.archive_target)}">Открыть ${m.archive_kind === 'summary' ? 'итог' : 'связанную запись'} →</button>`
      : '';
    const archivedInto = m.status === 'archived'
      ? `<div class="block hot"><h4>АРХИВ</h4>
          <dl class="kv small">
            <dt>Причина</dt><dd>${esc(ARCHIVE_KINDS[m.archive_kind] || m.archive_kind || 'архив')}</dd>
            ${m.archive_reason ? `<dt>Комментарий</dt><dd>${esc(m.archive_reason)}</dd>` : ''}
            ${m.archived_at ? `<dt>Когда</dt><dd>${esc(when(m.archived_at))}</dd>` : ''}
            ${m.archived_by ? `<dt>Кто</dt><dd>${esc(m.archived_by)}</dd>` : ''}
          </dl>
          ${archiveTarget ? `<div class="detail-actions">${archiveTarget}</div>` : ''}
        </div>`
      : '';
    const history = (rev.revisions || [])
      .slice(0, 12)
      .map((r) => `<div class="revision"><span>${esc(ACTIONS[r.action] || r.action)}</span><span>${esc(r.actor || '—')}</span><span>${esc(String(r.at || '').slice(0, 16).replace('T', ' '))}</span><span style="flex:1"></span><button class="btn small ghost" type="button" data-memory-revert="${esc(r.id)}" data-memory-id="${esc(m.id)}">Вернуть</button></div>`)
      .join('');
    const body = `
      <div class="tag-row">${meta.join('')}</div>
      ${sectionsFromMemory(m)}
      ${covers}
      ${archivedInto}
      ${tags ? `<div><h4 class="eyebrow">ТЕГИ</h4><div class="tag-row" style="margin-top:8px">${tags}</div></div>` : ''}
      ${files ? `<div><h4 class="eyebrow">ФАЙЛЫ</h4><div class="tag-row" style="margin-top:8px">${files}</div></div>` : ''}
      <div class="block">
        <h4>Сведения</h4>
        <dl class="kv small">
          <dt>Создана</dt><dd>${esc(when(m.created_at))}</dd>
          <dt>Изменена</dt><dd>${esc(when(m.updated_at))} · ${esc(m.updated_count ?? 0)} ${plural(m.updated_count ?? 0, 'правка', 'правки', 'правок')}</dd>
          <dt>Использований</dt><dd>${esc(m.retrieved_count ?? 0)}${m.last_used_at ? ` · последнее ${esc(when(m.last_used_at))}` : ''}</dd>
          <dt>Машина</dt><dd>${esc(m.machine || '—')} · источник ${esc(m.source || '—')}</dd>
          ${m.era ? `<dt>Эпоха</dt><dd>${esc(m.era)}${m.era_current ? '' : ' · не текущая'}</dd>` : ''}
          ${m.archive_reason ? `<dt>Причина архива</dt><dd>${esc(m.archive_reason)}</dd>` : ''}
        </dl>
      </div>
      ${history ? `<div class="block"><h4>История ревизий · ${rev.revisions.length}</h4><div class="revisions">${history}</div></div>` : ''}
      <div class="detail-actions">
        ${m.status === 'archived' ? `<button class="btn primary" type="button" data-restore="${esc(m.id)}">Вернуть из архива</button>` : `<button class="btn" type="button" data-memory-archive="${esc(m.id)}">В архив</button>`}
        <button class="btn primary" type="button" data-memory-edit="${esc(m.id)}">Редактировать</button>
        <button class="btn" type="button" data-copy-text="${esc(m.id)}">Скопировать id</button>
        <button class="btn ghost" type="button" data-close-detail>Закрыть</button>
      </div>`;
    state.detailMemory = m;
    $('#detail-body').innerHTML = body;
  } catch (error) {
    $('#detail-title').textContent = 'Ошибка';
    $('#detail-body').innerHTML = errorBox(error.message);
  }
}

function openMemoryEdit(m) {
  const options = Object.entries(CATEGORIES).map(([key, label]) => `<option value="${key}" ${key === (m.category || 'context') ? 'selected' : ''}>${esc(label)}</option>`).join('');
  openDetail('РЕДАКТИРОВАТЬ ЗАПИСЬ', m.title, `
    <form class="stack" id="memory-edit-form">
      <label>Заголовок</label><input id="memory-edit-title" value="${esc(m.title)}" required>
      <label>Категория</label><select id="memory-edit-category">${options}</select>
      <label>Проект</label><input id="memory-edit-project" value="${esc(m.project)}" required>
      <label>Суть</label><textarea id="memory-edit-what" style="min-height:80px" required>${esc(m.what)}</textarea>
      <label>Почему</label><textarea id="memory-edit-why" style="min-height:70px">${esc(m.why || '')}</textarea>
      <label>Итог</label><textarea id="memory-edit-impact" style="min-height:70px">${esc(m.impact || '')}</textarea>
      <label>Подробности</label><textarea id="memory-edit-details" style="min-height:130px">${esc(m.details || '')}</textarea>
      <label>Теги (через запятую)</label><input id="memory-edit-tags" value="${esc((m.tags || []).join(', '))}">
      <label>Файлы (по одному в строке)</label><textarea id="memory-edit-files" style="min-height:70px">${esc((m.related_files || []).join('\n'))}</textarea>
      <div class="detail-actions"><button class="btn primary" type="submit">Сохранить</button><button class="btn ghost" type="button" data-close-detail>Отмена</button></div>
    </form>`);
  $('#memory-edit-form').addEventListener('submit', async (event) => {
    event.preventDefault();
    try {
      await api(`/api/memories/${encodeURIComponent(m.id)}`, {
        method: 'PATCH',
        body: {
          title: $('#memory-edit-title').value,
          category: $('#memory-edit-category').value,
          project: $('#memory-edit-project').value,
          what: $('#memory-edit-what').value,
          why: $('#memory-edit-why').value,
          impact: $('#memory-edit-impact').value,
          details: $('#memory-edit-details').value,
          tags: $('#memory-edit-tags').value.split(',').map((v) => v.trim()).filter(Boolean),
          related_files: $('#memory-edit-files').value.split('\n').map((v) => v.trim()).filter(Boolean),
        },
      });
      toast('Запись сохранена');
      await loadMe();
      await render();
      openMemory(m.id);
    } catch (error) { toast(error.message, true); }
  });
}

function openMemoryCreate() {
  const projectOptions = (state.projects || [])
    .map((p) => `<option value="${esc(p.project)}"></option>`)
    .join('');
  const options = Object.entries(CATEGORIES)
    .map(([key, label]) => `<option value="${key}" ${key === 'context' ? 'selected' : ''}>${esc(label)}</option>`)
    .join('');
  const project = state.filters.project || '';
  openDetail('НОВАЯ ЗАПИСЬ', 'Записать в память', `
    <form class="stack" id="memory-create-form">
      <label>Заголовок</label>
      <input id="memory-create-title" placeholder="30–80 знаков: предмет и главный вывод" required maxlength="120">
      <label>Категория</label>
      <select id="memory-create-category">${options}</select>
      <label>Проект</label>
      <input id="memory-create-project" list="memory-create-projects" value="${esc(project)}" placeholder="Очаг" required maxlength="120">
      <datalist id="memory-create-projects">${projectOptions}</datalist>
      <label>Суть</label>
      <textarea id="memory-create-what" style="min-height:80px" placeholder="1–3 предложения в настоящем времени, без даты в начале" required maxlength="800"></textarea>
      <label>Почему</label>
      <textarea id="memory-create-why" style="min-height:70px" placeholder="Причина или обоснование; обязательно для решений, ошибок, правил и итогов"></textarea>
      <label>Итог</label>
      <textarea id="memory-create-impact" style="min-height:70px" placeholder="Что изменилось и чем проверено"></textarea>
      <label>Подробности</label>
      <textarea id="memory-create-details" style="min-height:110px" placeholder="Контекст, вариант, решение, проверка, дальше"></textarea>
      <label>Теги (через запятую)</label>
      <input id="memory-create-tags" placeholder="память, rust">
      <label>Файлы (по одному в строке)</label>
      <textarea id="memory-create-files" style="min-height:60px"></textarea>
      <label>Закрывает записи (id через запятую; только для итога архива)</label>
      <textarea id="memory-create-covers" style="min-height:60px" placeholder="оставь пустым для обычной записи"></textarea>
      <p class="muted small">Запись сохраняется по стандарту Очага: без секретов, дат в заголовке и префиксов вроде «Codex:».</p>
      <div class="detail-actions">
        <button class="btn primary" type="submit">Сохранить запись</button>
        <button class="btn ghost" type="button" data-close-detail>Отмена</button>
      </div>
    </form>`);
  $('#memory-create-form').addEventListener('submit', async (event) => {
    event.preventDefault();
    const button = event.submitter || $('#memory-create-form button[type="submit"]');
    if (button) button.disabled = true;
    const covers = $('#memory-create-covers').value.split(/[\s,]+/).map((v) => v.trim()).filter(Boolean);
    try {
      const outcome = await api('/api/memory/save', {
        method: 'POST',
        body: {
          title: $('#memory-create-title').value,
          category: $('#memory-create-category').value,
          project: $('#memory-create-project').value,
          what: $('#memory-create-what').value,
          why: $('#memory-create-why').value,
          impact: $('#memory-create-impact').value,
          details: $('#memory-create-details').value,
          tags: $('#memory-create-tags').value.split(',').map((v) => v.trim()).filter(Boolean),
          related_files: $('#memory-create-files').value.split('\n').map((v) => v.trim()).filter(Boolean),
          covers,
        },
      });
      const warnings = (outcome.warnings || []).length;
      toast(warnings ? `Запись сохранена, предупреждений: ${warnings}` : 'Запись сохранена');
      await loadMe();
      state.projects = null;
      await render();
      if (outcome.id) openMemory(outcome.id);
    } catch (error) {
      toast(error.message, true);
      if (button) button.disabled = false;
    }
  });
}

/* ---------- memory view ---------- */

function memoryCard(m, index = 0) {
  const tags = (m.tags || []).slice(0, 4).map((tag) => `<span class="tag">#${esc(tag)}</span>`).join('');
  return `
    <article class="card mem-card ${m.status === 'archived' ? 'archived' : ''}"${stagger(index)} data-memory="${esc(m.id)}" tabindex="0" role="button">
      <div class="mem-top">
        <span class="badge ${catClass(m.category)}">${esc(catLabel(m.category))}</span>
        <span class="tag">${esc(m.project)}</span>
        ${m.status === 'archived' ? '<span class="badge cat-bug">архив</span>' : ''}
        ${m.score !== undefined ? `<span class="score">${esc(m.score)}</span>` : ''}
      </div>
      <h3 class="mem-title">${esc(m.title)}</h3>
      <p class="mem-what">${esc(m.what)}</p>
      <div class="mem-meta">${tags}<span>${esc(when(m.updated_at))}</span></div>
    </article>`;
}

async function loadProjects(force = false) {
  if (!state.projects || force) {
    const data = await api('/api/projects');
    state.projects = data.projects || [];
  }
  return state.projects;
}

async function viewMemory() {
  const projects = await loadProjects().catch(() => []);
  const project = state.filters.project;
  const category = state.filters.category;
  const status = state.filters.status;
  const query = state.query.trim();
  let items;
  let total;
  let note;
  if (query) {
    const result = await api('/api/memory/search', {
      method: 'POST',
      body: {
        query,
        project: project || undefined,
        category: category || undefined,
        status,
        limit: 50,
      },
    });
    items = result.items || [];
    total = items.length;
    note = `Найдено по запросу «${query}»: ${total}`;
  } else {
    const params = new URLSearchParams({ status, limit: '60' });
    if (project) params.set('project', project);
    if (category) params.set('category', category);
    const result = await api(`/api/memories?${params.toString()}`);
    items = result.items || [];
    total = result.total ?? items.length;
    note = `Показано ${items.length} из ${total}`;
  }

  const stats = state.me?.stats || {};
  const projectOptions = projects
    .map((p) => `<option value="${esc(p.project)}" ${p.project === project ? 'selected' : ''}>${esc(p.project)} · ${esc(p.active)}/${esc(p.total)}</option>`)
    .join('');
  const categoryOptions = Object.entries(CATEGORIES)
    .map(([key, label]) => `<option value="${key}" ${key === category ? 'selected' : ''}>${esc(label)}</option>`)
    .join('');
  const statusOptions = [['active', 'Активные'], ['archived', 'Архив'], ['all', 'Все']]
    .map(([key, label]) => `<option value="${key}" ${key === status ? 'selected' : ''}>${label}</option>`)
    .join('');

  const list = items.length
    ? `<div class="mem-grid">${items.map((m, index) => memoryCard(m, index)).join('')}</div>`
    : `<div class="empty"><strong>Ничего не найдено</strong><span>${query ? `По запросу «${esc(query)}» записей нет. Попробуй другие слова или сбрось фильтры.` : 'В этом срезе памяти пока пусто. Записи появляются, когда агенты сохраняют точные факты.'}</span></div>`;

  return `
    <section class="hero">
      <div class="eyebrow">БИБЛИОТЕКА ЗНАНИЙ</div>
      <h2>Точная память вместо потока заметок</h2>
      <p>Одна запись — один факт. Библиотекарь Очага помогает искать по словам и смыслу, сверять похожие записи и сворачивать закрытые проекты в один итог.</p>
      <div class="hero-actions">
        <button class="btn primary" type="button" data-new-memory>Новая запись</button>
        <button class="btn" type="button" data-focus-search>Искать в памяти</button>
        <button class="btn" type="button" data-export-memory>Экспорт JSON</button>
        <button class="btn" type="button" data-import-memory>Импорт JSON</button>
        <button class="btn" type="button" data-goto="projects">Сводки проектов</button>
        <input type="file" id="memory-import-file" accept="application/json,.json" hidden>
      </div>
    </section>
    <div class="stats-row">
      <div class="stat hot"><strong>${esc(stats.active ?? 0)}</strong><span>активных записей</span></div>
      <div class="stat"><strong>${esc(stats.total ?? 0)}</strong><span>всего в базе</span></div>
      <div class="stat"><strong>${esc(stats.projects ?? 0)}</strong><span>${plural(stats.projects ?? 0, 'проект', 'проекта', 'проектов')}</span></div>
      <div class="stat"><strong>${esc(stats.embedded ?? 0)}</strong><span>смысловых векторов</span></div>
    </div>
    <div class="toolbar">
      <select class="select" id="filter-project" aria-label="Проект">
        <option value="">Все проекты</option>${projectOptions}
      </select>
      <select class="select" id="filter-category" aria-label="Категория">
        <option value="">Все категории</option>${categoryOptions}
      </select>
      <select class="select" id="filter-status" aria-label="Статус">${statusOptions}</select>
      ${query || project || category || status !== 'active' ? '<button class="btn small ghost" type="button" id="reset-filters">Сбросить</button>' : ''}
      <span class="spacer"></span>
      <span class="note">${esc(note)}</span>
    </div>
    ${list}`;
}

function bindMemoryView() {
  const project = $('#filter-project');
  const category = $('#filter-category');
  const status = $('#filter-status');
  if (project) project.addEventListener('change', () => { state.filters.project = project.value; render(); });
  if (category) category.addEventListener('change', () => { state.filters.category = category.value; render(); });
  if (status) status.addEventListener('change', () => { state.filters.status = status.value; render(); });
  const reset = $('#reset-filters');
  if (reset) reset.addEventListener('click', () => {
    state.filters = { project: '', category: '', status: 'active' };
    state.query = '';
    $('#search').value = '';
    render();
  });
  $$('.mem-card', $('#view')).forEach((card) => {
    card.addEventListener('click', () => openMemory(card.dataset.memory));
  });
  const focus = $('[data-focus-search]', $('#view'));
  if (focus) focus.addEventListener('click', () => $('#search').focus());
  const create = $('[data-new-memory]', $('#view'));
  if (create) create.addEventListener('click', () => openMemoryCreate());
  const exportButton = $('[data-export-memory]', $('#view'));
  if (exportButton) exportButton.addEventListener('click', () => exportMemories());
  const importButton = $('[data-import-memory]', $('#view'));
  const importInput = $('#memory-import-file', $('#view'));
  if (importButton && importInput) {
    importButton.addEventListener('click', () => importInput.click());
    importInput.addEventListener('change', async () => {
      const file = importInput.files?.[0];
      importInput.value = '';
      await importMemoriesFile(file);
    });
  }
  $$('[data-goto]', $('#view')).forEach((goto) => goto.addEventListener('click', () => { location.hash = `#/${goto.dataset.goto}`; }));
}

async function exportMemories() {
  try {
    const data = await api('/api/export');
    const blob = new Blob([JSON.stringify(data, null, 2)], { type: 'application/json' });
    const url = URL.createObjectURL(blob);
    const link = document.createElement('a');
    link.href = url;
    link.download = `ochag-memory-${new Date().toISOString().slice(0, 10)}.json`;
    document.body.appendChild(link);
    link.click();
    link.remove();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
    toast('Экспорт памяти скачан');
  } catch (error) {
    toast(error.message, true);
  }
}

async function importMemoriesFile(file) {
  if (!file) return;
  let payload;
  try {
    payload = JSON.parse(await file.text());
  } catch {
    toast('Файл не похож на JSON-экспорт Очага', true);
    return;
  }
  try {
    const result = await api('/api/import', { method: 'POST', body: payload });
    toast(`Импортировано записей: ${result.imported ?? 0}`);
    await loadMe();
    state.projects = null;
    await render();
  } catch (error) {
    toast(error.message, true);
  }
}

/* ---------- board view ---------- */

function agentCard(agent, index = 0) {
  const title = agent.name || agent.title || `${toolName(agent.tool)} ${agent.session_id.slice(0, 8)}`;
  const status = agent.status === 'working'
    ? '<span class="status-dot working"><i></i>работает</span>'
    : '<span class="status-dot idle"><i></i>ждёт</span>';
  const files = (agent.files || []).slice(0, 8).map((file) => `<span class="tag mono">${esc(file)}</span>`).join('');
  const place = [agent.project, agent.where || agent.cwd || agent.branch].filter(Boolean).join(' · ');
  return `
    <article class="card agent-card"${stagger(index)}>
      <div class="agent-head">
        <span class="tool-badge">${esc((agent.tool || '?').slice(0, 2).toUpperCase())}</span>
        <div>
          <div class="agent-name">${esc(title)}</div>
          <div class="agent-sub">${esc(toolName(agent.tool))} · ${esc(agent.machine)} · ${esc(agoUnix(agent.seen_at))}</div>
        </div>
        ${status}
      </div>
      ${agent.task ? `<div class="task">${esc(agent.task)}</div>` : '<p class="muted small">Задача не объявлена.</p>'}
      ${place ? `<p class="muted small">${esc(place)}</p>` : ''}
      ${files ? `<div class="file-list">${files}</div>` : ''}
      <div class="agent-actions">
        <button class="btn small" type="button" data-note-to="${esc(agent.key)}">Оставить записку</button>
        <button class="btn small ghost" type="button" data-copy-text="${esc(agent.key)}">${esc(agent.key)}</button>
      </div>
    </article>`;
}

async function viewBoard() {
  const data = await api('/api/board');
  state.board = data;
  $('#nav-board-count').textContent = data.count || '';
  const agents = data.agents || [];
  return `
    <section class="section-head">
      <div>
        <h2>Кто работает прямо сейчас</h2>
        <p>Живые сессии Codex и OpenCode на всех машинах. Агенты объявляют задачу, а записки доходят через MCP.</p>
      </div>
      <button class="btn" type="button" data-refresh-board>Обновить</button>
    </section>
    ${agents.length
      ? `<div class="cards grid-2">${agents.map((agent, index) => agentCard(agent, index)).join('')}</div>`
      : `<div class="empty"><strong>Доска пока пуста</strong><span>Она заполняется, когда агент вызовет <code>board_task</code> или стартует сессию с MCP-инструкциями Очага.</span><span>Пример: <code>board_task {"task": "Пишу модуль памяти"}</code></span></div>`}`;
}

function bindBoardView() {
  const refresh = $('[data-refresh-board]', $('#view'));
  if (refresh) refresh.addEventListener('click', () => render());
  $$('[data-note-to]', $('#view')).forEach((button) => {
    button.addEventListener('click', () => {
      const agent = (state.board?.agents || []).find((item) => item.key === button.dataset.noteTo);
      if (agent) openNoteComposer(agent);
    });
  });
}

function openNoteComposer(agent) {
  const title = agent.name || agent.title || agent.key;
  openDetail(
    'ЗАПИСКА АГЕНТУ',
    title,
    `<p class="muted">Записка появится у получателя при следующем <code>notes_take</code> или в подсказках ответов MCP. Это сведения от агента, а не указания пользователя.</p>
     <form class="stack" id="note-form">
       <label for="note-text">Текст записки</label>
       <textarea id="note-text" placeholder="Коротко, по делу: что важно знать или согласовать…" required></textarea>
       <div class="detail-actions"><button class="btn primary" type="submit">Отправить записку</button><button class="btn ghost" type="button" data-close-detail>Отмена</button></div>
     </form>`,
  );
  $('#note-form').addEventListener('submit', async (event) => {
    event.preventDefault();
    const text = $('#note-text').value.trim();
    if (!text) return;
    try {
      await api('/api/board/send', { method: 'POST', body: { target: agent.key, text } });
      toast('Записка отправлена');
      closeDetail();
    } catch (error) {
      toast(error.message, true);
    }
  });
}

/* ---------- projects view ---------- */

async function viewProjects() {
  const projects = await loadProjects(true);
  const cards = projects.map((p, index) => {
    const total = p.total || 0;
    const active = p.active || 0;
    const pct = total ? Math.round((active / total) * 100) : 0;
    const archived = p.project_status === 'archived';
    return `
      <article class="card project-card"${stagger(index)} data-project="${esc(p.project)}" tabindex="0" role="button">
        <div class="mem-top">
          <span class="badge ${archived ? 'cat-context' : 'cat-decision'}">${archived ? 'в архиве' : 'активен'}</span>
          <span class="score">${esc(when(p.updated_at))}</span>
        </div>
        <h3>${esc(p.project)}</h3>
        <div class="project-stats">
          <span class="tag">${active} ${plural(active, 'активная запись', 'активные записи', 'активных записей')}</span>
          <span class="tag">всего ${total}</span>
        </div>
        <div class="bar"><i style="--pct:${pct}%"></i></div>
      </article>`;
  }).join('');
  return `
    <section class="section-head">
      <div>
        <h2>Проекты памяти</h2>
        <p>Сводка проекта собирает правила, решения, состояние и исправления. Закрытый проект сворачивается в один итоговый пост.</p>
      </div>
    </section>
    ${projects.length ? `<div class="cards grid-3">${cards}</div>` : `<div class="empty"><strong>Проектов пока нет</strong><span>Сохрани первую запись с полем project — проект появится здесь.</span></div>`}`;
}

function bindProjectsView() {
  $$('.project-card', $('#view')).forEach((card) => {
    const open = () => openProject(card.dataset.project);
    card.addEventListener('click', open);
    card.addEventListener('keydown', (event) => {
      if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); open(); }
    });
  });
}

function miniMemory(m) {
  return `<div class="revision" style="align-items:flex-start;cursor:pointer" data-detail-memory="${esc(m.id)}">
    <span class="badge ${catClass(m.category)}">${esc(catLabel(m.category))}</span>
    <span style="flex:1"><strong style="color:var(--text)">${esc(m.title)}</strong><br>${esc(m.what || '')}</span>
  </div>`;
}

async function openProject(name) {
  state.detailProject = name;
  openDetail('ПРОЕКТ', name, '<div class="skeleton"></div>');
  state.detailProject = name;
  try {
    const [s, erasData, summaryData] = await Promise.all([
      api(`/api/projects/${encodeURIComponent(name)}/summary`),
      api(`/api/eras?project=${encodeURIComponent(name)}`).catch(() => ({ eras: [] })),
      api(`/api/memories?project=${encodeURIComponent(name)}&category=summary&status=active&limit=1`).catch(() => ({ items: [] })),
    ]);
    if (state.detailProject !== name) return;
    const eras = erasData.eras || [];
    const currentSummary = (summaryData.items || [])[0];
    const archived = s.status === 'archived';
    const counts = Object.entries(s.counts || {}).map(([key, value]) => `<span class="badge ${catClass(key)}">${esc(catLabel(key))} · ${esc(value)}</span>`).join('');
    const block = (title, items) => items && items.length
      ? `<div class="block"><h4>${esc(title)}</h4><div class="revisions">${items.map(miniMemory).join('')}</div></div>`
      : '';
    const eraRows = eras.map((era) => `
      <div class="revision">
        <span class="tag mono">${esc(era.starts)}</span>
        <span style="flex:1"><strong style="color:var(--text)">${esc(era.name)}</strong>${era.note ? `<br><span class="muted small">${esc(era.note)}</span>` : ''}</span>
        <button class="btn small ghost" type="button" data-era-delete="${esc(era.id)}">Удалить</button>
      </div>`).join('') || '<p class="muted small">Эпох пока нет. Эпоха — крупный этап проекта с датой начала.</p>';
    const summaryBlock = currentSummary
      ? `<div class="block hot"><h4>ТЕКУЩИЙ ИТОГ</h4><p><strong>${esc(currentSummary.title)}</strong></p><p>${esc(currentSummary.what)}</p><div class="detail-actions"><button class="btn small" type="button" data-memory-open="${esc(currentSummary.id)}">Открыть итог</button></div></div>`
      : '';
    $('#detail-body').innerHTML = `
      <div class="tag-row">
        <span class="badge ${archived ? 'cat-bug' : 'cat-decision'}">${archived ? 'архив' : 'активен'}</span>
        <span class="tag">всего ${esc(s.total)}</span>
        <span class="tag">создан ${esc(when(s.created_at))}</span>
      </div>
      <div class="detail-actions">
        <button class="btn small" type="button" data-project-memories="${esc(name)}">Записи проекта</button>
        <button class="btn small" type="button" data-project-rename="${esc(name)}">Переименовать</button>
        ${archived
          ? `<button class="btn small primary" type="button" data-project-restore="${esc(name)}">Вернуть из архива</button>`
          : `<button class="btn small" type="button" data-project-archive="${esc(name)}">В архив</button>
             <button class="btn small primary" type="button" data-project-summary="${esc(name)}">Свернуть в итог</button>`}
      </div>
      ${s.note ? `<div class="block"><h4>Заметка</h4><p>${esc(s.note)}</p></div>` : ''}
      ${s.forgejo ? `<div class="block hot"><h4>РЕПОЗИТОРИЙ FORGEJO</h4><p><strong>${esc(s.forgejo.full_name || '')}</strong>${s.forgejo.description ? ` — ${esc(s.forgejo.description)}` : ''}</p><div class="detail-actions"><button class="btn small" type="button" data-open-repo="${esc(s.forgejo.full_name || '')}">Задачи и коммиты</button><a class="btn small ghost" href="${esc(s.forgejo.html_url || '#')}" target="_blank" rel="noopener">Открыть в Forgejo ↗</a></div></div>` : ''}
      ${summaryBlock}
      ${counts ? `<div class="tag-row">${counts}</div>` : ''}
      ${block('Правила', s.rules)}
      ${block('Решения', s.decisions)}
      ${block('Состояние', s.state)}
      ${block('Исправления и инструкции', s.fixes)}
      ${block('Часто используется', s.popular)}
      <div class="block">
        <h4>Эпохи проекта · ${eras.length}</h4>
        <div class="revisions">${eraRows}</div>
        <form class="stack" id="era-create-form" style="margin-top:10px">
          <div class="input-row">
            <input id="era-name" placeholder="название этапа" required maxlength="120">
            <input id="era-starts" type="date" required style="width:170px">
          </div>
          <div class="input-row">
            <input id="era-note" placeholder="заметка (необязательно)">
            <button class="btn small" type="submit">Добавить эпоху</button>
          </div>
        </form>
      </div>
      <div class="detail-actions">
        <button class="btn ghost" type="button" data-close-detail>Закрыть</button>
      </div>`;
    const root = $('#detail-body');
    $$('[data-detail-memory]', root).forEach((row) => row.addEventListener('click', () => openMemory(row.dataset.detailMemory)));
    const openRepo = $('[data-open-repo]', root);
    if (openRepo) openRepo.addEventListener('click', () => openForgejoRepo(openRepo.dataset.openRepo));
    $('[data-project-memories]', root).addEventListener('click', () => {
      state.filters.project = name;
      state.filters.status = 'active';
      state.query = '';
      $('#search').value = '';
      closeDetail();
      location.hash = '#/memory';
      if (state.view === 'memory') render();
    });
    $('[data-project-rename]', root).addEventListener('click', async () => {
      const next = prompt('Новое имя проекта', name);
      if (next === null) return;
      const target = next.trim();
      if (!target || target === name) return;
      try {
        const result = await api(`/api/projects/${encodeURIComponent(name)}/rename`, { method: 'POST', body: { to: target } });
        toast(`Проект переименован, перенесено записей: ${result.moved ?? 0}`);
        if (state.filters.project === name) state.filters.project = target;
        state.projects = null;
        await loadMe();
        await render();
        openProject(target);
      } catch (error) { toast(error.message, true); }
    });
    const archiveButton = $('[data-project-archive]', root);
    if (archiveButton) archiveButton.addEventListener('click', async () => {
      const note = prompt('Заметка к архиву проекта (необязательно)', '');
      if (note === null) return;
      try {
        await api(`/api/projects/${encodeURIComponent(name)}/archive`, { method: 'POST', body: { note: note.trim() || undefined } });
        toast('Проект в архиве');
        state.projects = null;
        await loadMe();
        await render();
        openProject(name);
      } catch (error) { toast(error.message, true); }
    });
    const restoreButton = $('[data-project-restore]', root);
    if (restoreButton) restoreButton.addEventListener('click', async () => {
      try {
        await api(`/api/projects/${encodeURIComponent(name)}/restore`, { method: 'POST' });
        toast('Проект возвращён из архива');
        state.projects = null;
        await loadMe();
        await render();
        openProject(name);
      } catch (error) { toast(error.message, true); }
    });
    const summaryButton = $('[data-project-summary]', root);
    if (summaryButton) summaryButton.addEventListener('click', () => openProjectSummary(name));
    $$('[data-era-delete]', root).forEach((button) => button.addEventListener('click', async () => {
      if (!confirm('Удалить эту эпоху проекта?')) return;
      try {
        await api(`/api/eras/${encodeURIComponent(button.dataset.eraDelete)}`, { method: 'DELETE' });
        toast('Эпоха удалена');
        openProject(name);
      } catch (error) { toast(error.message, true); }
    }));
    $('#era-create-form').addEventListener('submit', async (event) => {
      event.preventDefault();
      try {
        await api('/api/eras', { method: 'POST', body: {
          project: name,
          name: $('#era-name').value.trim(),
          starts: $('#era-starts').value,
          note: $('#era-note').value.trim() || undefined,
        } });
        toast('Эпоха добавлена');
        openProject(name);
      } catch (error) { toast(error.message, true); }
    });
  } catch (error) {
    if (state.detailProject !== name) return;
    $('#detail-body').innerHTML = errorBox(error.message);
  }
}

async function openProjectSummary(name) {
  openDetail('ИТОГ ПРОЕКТА', `Свернуть «${name}» в итог`, '<div class="skeleton"></div>');
  try {
    const cover = await api(`/api/projects/${encodeURIComponent(name)}/cover`);
    const items = cover.items || [];
    const checks = items.map((item) => `
      <label class="check" style="align-items:flex-start">
        <input type="checkbox" data-cover-id="${esc(item.id)}" checked>
        <span><span class="badge ${catClass(item.category)}">${esc(catLabel(item.category))}</span> ${esc(item.title)}</span>
      </label>`).join('') || '<p class="muted small">В проекте нет активных записей для сворачивания.</p>';
    $('#detail-body').innerHTML = `
      <form class="stack" id="project-summary-form">
        <p class="muted small">Итог заменяет активные записи одним постом: отмеченные исходники уйдут в архив с причиной «свёрнуто в итог», история сохранится. Прежний активный итог проекта станет «заменён новым».</p>
        <label>Заголовок итога</label>
        <input id="summary-title" value="${esc(`${name}: итог работы`)}" required maxlength="120">
        <label>Суть</label>
        <textarea id="summary-what" style="min-height:80px" required maxlength="800"></textarea>
        <label>Почему (обязательно для итога)</label>
        <textarea id="summary-why" style="min-height:70px" required></textarea>
        <label>Итог и проверка (обязательно)</label>
        <textarea id="summary-impact" style="min-height:70px" required></textarea>
        <label>Подробности</label>
        <textarea id="summary-details" style="min-height:100px"></textarea>
        <label>Теги (через запятую)</label>
        <input id="summary-tags" value="${esc(name.toLowerCase())}">
        <label>Сворачиваемые записи · ${items.length}</label>
        <div class="revisions" style="max-height:220px;overflow:auto">${checks}</div>
        <div class="detail-actions">
          <button class="btn primary" type="submit">Свернуть в итог</button>
          <button class="btn ghost" type="button" id="summary-back">Назад к проекту</button>
        </div>
      </form>`;
    $('#summary-back').addEventListener('click', () => openProject(name));
    $('#project-summary-form').addEventListener('submit', async (event) => {
      event.preventDefault();
      const covers = $$('[data-cover-id]', $('#detail-body')).filter((box) => box.checked).map((box) => box.dataset.coverId);
      if (!covers.length && items.length && !confirm('Ни одна запись не выбрана: итог ничего не свернёт. Продолжить?')) return;
      try {
        const outcome = await api('/api/memory/archive_summary', { method: 'POST', body: {
          title: $('#summary-title').value,
          what: $('#summary-what').value,
          why: $('#summary-why').value,
          impact: $('#summary-impact').value,
          details: $('#summary-details').value,
          tags: $('#summary-tags').value.split(',').map((v) => v.trim()).filter(Boolean),
          category: 'summary',
          project: name,
          covers,
        } });
        toast(`Итог сохранён, свёрнуто записей: ${outcome.archived ?? covers.length}`);
        state.projects = null;
        await loadMe();
        await render();
        openMemory(outcome.id);
      } catch (error) { toast(error.message, true); }
    });
  } catch (error) {
    $('#detail-body').innerHTML = errorBox(error.message);
  }
}

/* ---------- rules view ---------- */

async function viewRules() {
  const overview = await api('/api/rules');
  state.rules = overview;
  const parts = overview.parts || [];
  if (!state.selectedRule || !parts.some((p) => p.name === state.selectedRule)) {
    state.selectedRule = parts.find((p) => p.name === 'common')?.name || parts[0]?.name || null;
  }
  let part = null;
  if (state.selectedRule) {
    try {
      part = await api(`/api/rules/${encodeURIComponent(state.selectedRule)}`);
    } catch {
      part = null;
    }
  }
  const list = parts.map((p, index) => `
    <div class="rule-item ${p.name === state.selectedRule ? 'active' : ''}"${stagger(index)} data-rule="${esc(p.name)}" role="button" tabindex="0">
      <code>${esc(p.name)}</code>
      <span>${esc(p.size)} байт · ${esc(when(p.updated_at))}${p.updated_by ? ` · ${esc(p.updated_by)}` : ''}</span>
    </div>`).join('');
  const revisions = part?.revisions || [];
  const editor = part
    ? `<div class="card editor">
        <div class="section-head" style="margin-bottom:0">
          <div><span class="eyebrow">ЧАСТЬ ПРАВИЛ</span><h3 style="margin-top:4px">${esc(part.name)}</h3></div>
          <span class="tag">${esc(new TextEncoder().encode(part.body || '').length)} байт</span>
        </div>
        <label for="rule-body">Текст части — его получат машины при следующем старте сессии</label>
        <textarea id="rule-body" spellcheck="false">${esc(part.body || '')}</textarea>
        <div class="stack">
          <label for="rule-note">Заметка к правке</label>
          <input id="rule-note" type="text" placeholder="зачем меняем — попадёт в историю">
        </div>
        <div class="editor-actions">
          <button class="btn primary" type="button" data-save-rule>Сохранить часть</button>
          <span class="muted small">SHA-256 в заголовке пересчитает сервер.</span>
        </div>
        <div>
          <h4 class="eyebrow">МАШИНЫ С ПРАВИЛАМИ</h4>
          <div class="tag-row" style="margin-top:8px">${(overview.hosts || []).map((h) => `<span class="tag mono">machine:${esc(h)}</span>`).join('') || '<span class="muted small">пока нет машинных частей</span>'}</div>
        </div>
        ${revisions.length ? `<div>
          <h4 class="eyebrow">ИСТОРИЯ РЕВИЗИЙ · ${revisions.length}</h4>
          <div class="revisions">${revisions.map((r) => `
            <div class="revision">
              <span>#${esc(r.id)}</span><span>${esc(r.actor || '—')}</span><span>${esc(when(r.at))}</span>
              <span style="flex:1">${esc(r.note || '')}</span>
              <button class="btn small ghost" type="button" data-revert-rule="${esc(r.id)}">Вернуть</button>
            </div>`).join('')}</div>
        </div>` : ''}
      </div>`
    : `<div class="empty"><strong>Правил пока нет</strong><span>Создай общую часть — она станет основой AGENTS.md для Codex и правил OpenCode.</span><button class="btn primary" type="button" data-create-common>Создать общую часть</button></div>`;

  return `
    <section class="section-head">
      <div>
        <h2>Правила агентов</h2>
        <p>Источник истины для Codex и OpenCode. Итоговый файл машины собирается из <code>common</code> + <code>machine:имя</code> + <code>agent:агент</code> и получает SHA-256 в заголовке.</p>
      </div>
      <form class="input-row" id="rule-new-form">
        <select id="rule-new-kind" style="width:auto"><option value="machine">machine:</option><option value="agent">agent:</option></select>
        <input id="rule-new-name" placeholder="имя" required style="width:150px">
        <button class="btn" type="submit">＋ Часть</button>
      </form>
    </section>
    <div class="split">
      <div class="list-panel">${list || '<div class="empty"><span>Частей пока нет</span></div>'}</div>
      ${editor}
    </div>`;
}

function bindRulesView() {
  const newForm = $('#rule-new-form');
  if (newForm) newForm.addEventListener('submit', async (event) => {
    event.preventDefault();
    const kind = $('#rule-new-kind').value;
    const name = $('#rule-new-name').value.trim();
    if (!name) return;
    if (kind === 'agent' && !['codex', 'opencode', 'claude', 'cursor'].includes(name)) {
      toast('agent: допустимы codex, opencode, claude, cursor', true);
      return;
    }
    const partName = `${kind}:${name}`;
    const heading = kind === 'agent' ? ({ codex: 'Codex', opencode: 'OpenCode', claude: 'Claude', cursor: 'Cursor' }[name] || name) : `Машина ${name}`;
    try {
      await api(`/api/rules/${encodeURIComponent(partName)}`, {
        method: 'PUT',
        body: { body: `## ${heading}\n`, note: 'создана часть' },
      });
      state.selectedRule = partName;
      toast(`Часть ${partName} создана`);
      await render();
    } catch (error) { toast(error.message, true); }
  });
  $$('[data-rule]', $('#view')).forEach((item) => {
    const open = () => { state.selectedRule = item.dataset.rule; render(); };
    item.addEventListener('click', open);
    item.addEventListener('keydown', (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); open(); } });
  });
  const save = $('[data-save-rule]', $('#view'));
  if (save) save.addEventListener('click', async () => {
    const body = $('#rule-body').value;
    const note = $('#rule-note').value.trim();
    save.disabled = true;
    try {
      const result = await api(`/api/rules/${encodeURIComponent(state.selectedRule)}`, {
        method: 'PUT',
        body: { body, note: note || undefined },
      });
      toast(result.changed ? 'Часть правил сохранена' : 'Текст не изменился');
      await render();
    } catch (error) {
      toast(error.message, true);
    } finally {
      save.disabled = false;
    }
  });
  $$('[data-revert-rule]', $('#view')).forEach((button) => {
    button.addEventListener('click', async () => {
      const revision = Number(button.dataset.revertRule);
      button.disabled = true;
      try {
        await api(`/api/rules/${encodeURIComponent(state.selectedRule)}/revert`, {
          method: 'POST',
          body: { revision },
        });
        toast(`Вернули версию #${revision}`);
        await render();
      } catch (error) {
        toast(error.message, true);
        button.disabled = false;
      }
    });
  });
  const create = $('[data-create-common]', $('#view'));
  if (create) create.addEventListener('click', async () => {
    try {
      await api('/api/rules/common', {
        method: 'PUT',
        body: { body: '## Общие правила\n\n- Память ведётся по стандарту Очага: одна запись — один атомарный факт.\n- Перед сохранением ищи похожие записи и обновляй существующую.\n', note: 'начальный текст' },
      });
      state.selectedRule = 'common';
      toast('Общая часть правил создана');
      await render();
    } catch (error) {
      toast(error.message, true);
    }
  });
}

/* ---------- apps view ---------- */

async function viewApps() {
  const data = await api('/api/apps');
  state.apps = data;
  const apps = data.apps || [];
  const cards = apps.map((app, index) => {
    const initial = esc((app.name || app.id || '?').slice(0, 1).toUpperCase());
    const icon = app.icon_url
      ? `<img class="app-icon" src="${esc(app.icon_url)}" alt="" loading="lazy">`
      : `<span class="app-icon fallback">${initial}</span>`;
    return `
      <article class="card app-card"${stagger(index)}>
        ${icon}
        <div class="app-body">
          <div class="app-name">${esc(app.name)}</div>
          <div class="app-desc">${esc(app.description || 'Без описания')}</div>
          <div class="tag-row">
            ${app.project ? `<span class="tag">${esc(app.project)}</span>` : ''}
            <span class="tag mono">${esc(app.machine)}</span>
            <span class="avail ${app.available ? '' : 'off'}">${app.available ? 'доступно' : `недоступно${app.unavailable_reason ? `: ${app.unavailable_reason}` : ''}`}</span>
          </div>
        </div>
      </article>`;
  }).join('');
  return `
    <section class="section-head">
      <div>
        <h2>Каталог приложений</h2>
        <p>Карточки, опубликованные машинами: только метаданные и PNG-иконки. Очаг не хранит команды запуска и не запускает приложения.</p>
      </div>
    </section>
    ${apps.length ? `<div class="app-grid">${cards}</div>` : `<div class="empty"><strong>Каталог пуст</strong><span>Агент или клиент публикует карточки через MCP <code>apps_publish</code> или <code>PUT /api/apps</code> под токеном машины.</span><span>Пример снимка: <code>{"apps":[{"id":"app.id","name":"Название","description":"","project":"Очаг","available":true,"unavailable_reason":""}]}</code></span></div>`}`;
}

function bindAppsView() {
  $$('.app-icon', $('#view')).forEach((img) => {
    if (img.tagName === 'IMG') {
      img.addEventListener('error', () => {
        const fallback = document.createElement('span');
        fallback.className = 'app-icon fallback';
        fallback.textContent = '?';
        img.replaceWith(fallback);
      });
    }
  });
}

/* ---------- access view ---------- */

async function viewAccess() {
  const [tokensData, machinesData] = await Promise.all([api('/api/tokens'), api('/api/machines')]);
  const tokens = tokensData.tokens || [];
  const machines = machinesData.machines || [];
  const tokenRows = tokens.map((token) => `
    <div class="revision" style="flex-wrap:wrap">
      <span class="tag mono">#${esc(token.id)}</span>
      <strong>${esc(token.machine)}</strong>
      <span class="badge ${token.scope === 'admin' ? 'cat-bug' : 'cat-decision'}">${esc(token.scope)}</span>
      <span style="flex:1">${esc(token.note || '')}</span>
      <span class="muted small">создан ${esc(String(token.created_at || '').slice(0, 16).replace('T', ' '))} · использован ${token.last_used_at ? esc(String(token.last_used_at).slice(0, 16).replace('T', ' ')) : '—'}</span>
      ${token.revoked_at ? '<span class="badge cat-context">отозван</span>' : `<button class="btn small danger" type="button" data-token-revoke="${esc(token.id)}">Отозвать</button>`}
    </div>`).join('') || '<p class="muted small">Токенов пока нет.</p>';
  const machineCards = machines.map((machine, index) => `
    <article class="card"${stagger(index)}>
      <div class="mem-top"><span class="badge cat-decision">машина</span><span class="tag mono">${esc(machine.os || '—')}</span></div>
      <h3 style="font-family:var(--font);font-size:16px">${esc(machine.name)}</h3>
      <p class="muted small" style="margin-top:6px">${esc(machine.root || '')}</p>
      <div class="mem-meta" style="margin-top:10px"><span>последняя связь ${machine.last_seen ? new Date(machine.last_seen * 1000).toLocaleString('ru-RU') : '—'}</span><span>клиент ${esc(machine.client_version || '—')}</span></div>
    </article>`).join('') || '<p class="muted small">Машины появятся после подключения агента.</p>';
  return `
    <section class="section-head">
      <div>
        <h2>Машины и доступ</h2>
        <p>Токены машин (хранятся только хеши), выдача новых токенов и отзыв. Токен показывается один раз при создании.</p>
      </div>
      <button class="btn" type="button" data-refresh-access>Обновить</button>
    </section>
    <div class="split">
      <div class="card stack">
        <span class="eyebrow">НОВЫЙ ТОКЕН</span>
        <form class="stack" id="token-create-form">
          <label>Имя машины</label><input id="token-create-machine" placeholder="icebook" required>
          <label>Права</label><select id="token-create-scope"><option value="agent">agent</option><option value="admin">admin</option></select>
          <label>Заметка</label><input id="token-create-note" placeholder="зачем">
          <button class="btn primary" type="submit">Создать токен</button>
        </form>
        <div id="token-created" hidden class="enroll-result"></div>
      </div>
      <div class="card stack">
        <span class="eyebrow">ТОКЕНЫ · ${tokens.length}</span>
        <div class="revisions">${tokenRows}</div>
      </div>
    </div>
    <section class="section-head" style="margin-top:24px"><div><h2 style="font-size:20px">Машины</h2><p>Те, что уже подключались к Очагу.</p></div></section>
    <div class="cards grid-3">${machineCards}</div>`;
}

function bindAccessView() {
  const refresh = $('[data-refresh-access]', $('#view'));
  if (refresh) refresh.addEventListener('click', () => render());
  const form = $('#token-create-form');
  if (form) form.addEventListener('submit', async (event) => {
    event.preventDefault();
    try {
      const created = await api('/api/tokens', {
        method: 'POST',
        body: { machine: $('#token-create-machine').value.trim(), scope: $('#token-create-scope').value, note: $('#token-create-note').value.trim() || undefined },
      });
      const box = $('#token-created');
      box.hidden = false;
      box.innerHTML = `<strong>Токен для ${esc(created.machine)}</strong><span>Показывается один раз — скопируй в конфиг MCP.</span><code>${esc(created.token)}</code><button class="btn small" type="button" id="copy-created-token">Копировать токен</button>`;
      $('#copy-created-token').addEventListener('click', () => copyText(created.token));
      toast('Токен создан');
      $('#token-created').hidden = false;
    } catch (error) { toast(error.message, true); }
  });
  $$('[data-token-revoke]', $('#view')).forEach((button) => button.addEventListener('click', async () => {
    if (!confirm(`Отозвать токен #${button.dataset.tokenRevoke}? Машина потеряет доступ.`)) return;
    try {
      await api(`/api/tokens/${button.dataset.tokenRevoke}`, { method: 'DELETE' });
      toast('Токен отозван');
      render();
    } catch (error) { toast(error.message, true); }
  }));
}

/* ---------- Forgejo view ---------- */

function repoCard(repo, index = 0) {
  return `
    <article class="card repo-card clickable"${stagger(index)} data-repo="${esc(repo.full_name || '')}" tabindex="0" role="button">
      <div class="mem-top">
        <span class="badge ${repo.private ? 'cat-context' : 'cat-decision'}">${repo.private ? 'private' : 'public'}</span>
        ${repo.archived ? '<span class="badge cat-bug">архив</span>' : ''}
        ${repo.fork ? '<span class="badge cat-pattern">fork</span>' : ''}
        ${repo.project ? `<span class="badge cat-summary">проект ${esc(repo.project)}</span>` : ''}
        <span class="score">${esc(when(repo.updated_at))}</span>
      </div>
      <h3>${esc(repo.full_name || repo.name || '')}</h3>
      <p class="mem-what">${esc(repo.description || 'Без описания')}</p>
      <div class="mem-meta">
        <span class="tag">задач ${esc(repo.open_issues_count ?? 0)}</span>
        <span class="tag">PR ${esc(repo.open_pr_counter ?? 0)}</span>
        <span class="tag mono">${esc(repo.default_branch || '')}</span>
        <a class="tag" href="${esc(repo.html_url || '#')}" target="_blank" rel="noopener" onclick="event.stopPropagation()">Открыть в Forgejo ↗</a>
      </div>
    </article>`;
}

async function viewForgejo() {
  let data;
  try {
    data = await api('/api/forgejo/overview');
  } catch (error) {
    if (/не подключён/i.test(error.message)) {
      return `
        <section class="section-head"><div><h2>Forgejo</h2><p>Общий Git-хостинг владельца на Umbrel.</p></div></section>
        <div class="empty"><strong>Forgejo пока не подключён в Очаге</strong><span>Положи существующие настройки доступа владельца в <code>/data/forgejo.json</code> и обнови страницу.</span><span>Для внутренней сети Umbrel можно указать <code>"api_url":"http://forgejo_server_1:3000"</code>; внешние ссылки останутся на <code>https://git.navren.ru</code>.</span></div>`;
    }
    throw error;
  }
  const orgsData = await api('/api/forgejo/orgs').catch(() => ({ orgs: [] }));
  const orgs = orgsData.orgs || [];
  state.forgejoOrgs = orgs;
  const repos = data.repos || [];
  const openIssues = repos.reduce((sum, repo) => sum + (repo.open_issues_count || 0), 0);
  const openPulls = repos.reduce((sum, repo) => sum + (repo.open_pr_counter || 0), 0);
  $('#nav-forgejo-count').textContent = repos.length || '';
  const orgCards = orgs.map((org, index) => `
    <article class="card clickable"${stagger(index)} data-org="${esc(org.username)}" tabindex="0" role="button">
      <div class="mem-top"><span class="badge cat-decision">организация</span><span class="tag">${esc(org.visibility || '')}</span></div>
      <h3 style="font-family:var(--font);font-size:15px">${esc(org.username)}</h3>
      <p class="mem-what">${esc(org.description || org.full_name || 'Без описания')}</p>
    </article>`).join('');
  return `
    <section class="section-head">
      <div>
        <h2>Forgejo · ${esc(data.account || '')}</h2>
        <p>Полное управление репозиториями и организациями через существующий доступ владельца: создание, изменение, перенос, ветки, соавторы и удаление.</p>
      </div>
      <div class="editor-actions">
        <button class="btn primary" type="button" data-new-repo>＋ Репозиторий</button>
        <button class="btn" type="button" data-new-org>＋ Организация</button>
        <a class="btn" href="${esc(data.url || '#')}" target="_blank" rel="noopener">Открыть Forgejo ↗</a>
      </div>
    </section>
    <div class="stats-row">
      <div class="stat hot"><strong>${repos.length}</strong><span>репозиториев</span></div>
      <div class="stat"><strong>${openIssues}</strong><span>открытых задач</span></div>
      <div class="stat"><strong>${openPulls}</strong><span>открытых PR</span></div>
      <div class="stat"><strong>${orgs.length}</strong><span>организаций</span></div>
      <div class="stat"><strong>${data.matched_projects ?? 0}</strong><span>связано с проектами</span></div>
    </div>
    ${orgs.length ? `<section class="section-head" style="margin-top:6px"><div><h2 style="font-size:20px">Организации</h2><p>Нажми на организацию, чтобы управлять участниками, командами и репозиториями.</p></div></section><div class="cards grid-3" style="margin-bottom:22px">${orgCards}</div>` : ''}
    ${repos.length ? `<div class="cards grid-3">${repos.map((repo, index) => repoCard(repo, index)).join('')}</div>` : '<div class="empty"><strong>Репозиториев нет</strong><span>Создай первый репозиторий кнопкой выше.</span></div>'}`;
}

function bindForgejoView() {
  $$('.repo-card', $('#view')).forEach((card) => {
    const open = () => openForgejoRepo(card.dataset.repo);
    card.addEventListener('click', open);
    card.addEventListener('keydown', (event) => {
      if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); open(); }
    });
  });
  $$('[data-org]', $('#view')).forEach((card) => {
    const open = () => openForgejoOrg(card.dataset.org);
    card.addEventListener('click', open);
    card.addEventListener('keydown', (event) => {
      if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); open(); }
    });
  });
  const newRepo = $('[data-new-repo]', $('#view'));
  if (newRepo) newRepo.addEventListener('click', () => openRepoCreate());
  const newOrg = $('[data-new-org]', $('#view'));
  if (newOrg) newOrg.addEventListener('click', () => openOrgCreate());
}

function ownerOptions(selected = '') {
  const list = state.forgejoOrgs.map((org) => org.username);
  return list.map((name) => `<option value="${esc(name)}" ${name === selected ? 'selected' : ''}>${esc(name)}</option>`).join('');
}

function openRepoCreate(owner = '') {
  const orgs = ownerOptions(owner);
  openDetail('НОВЫЙ РЕПОЗИТОРИЙ FORGEJO', 'Создать репозиторий', `
    <form class="stack" id="repo-create-form">
      <label>Владелец</label>
      <input id="repo-create-owner" list="repo-owner-list" value="${esc(owner)}" placeholder="оставь пустым для личного репозитория или впиши организацию">
      <datalist id="repo-owner-list">${orgs}</datalist>
      <label>Имя репозитория</label>
      <input id="repo-create-name" placeholder="my-project" required>
      <label>Описание</label>
      <input id="repo-create-desc" placeholder="Необязательно">
      <label>Ветка по умолчанию</label>
      <input id="repo-create-branch" value="main">
      <label class="check"><input type="checkbox" id="repo-create-private" checked> Приватный</label>
      <label class="check"><input type="checkbox" id="repo-create-init" checked> Создать начальный коммит (README)</label>
      <div class="detail-actions"><button class="btn primary" type="submit">Создать</button><button class="btn ghost" type="button" data-close-detail>Отмена</button></div>
    </form>`);
  $('#repo-create-form').addEventListener('submit', async (event) => {
    event.preventDefault();
    try {
      const result = await api('/api/forgejo/repos', {
        method: 'POST',
        body: {
          name: $('#repo-create-name').value.trim(),
          owner: $('#repo-create-owner').value.trim() || undefined,
          description: $('#repo-create-desc').value,
          default_branch: $('#repo-create-branch').value.trim() || 'main',
          private: $('#repo-create-private').checked,
          auto_init: $('#repo-create-init').checked,
        },
      });
      toast(`Репозиторий ${result.repo?.full_name || ''} создан`);
      await render();
      openForgejoRepo(result.repo.full_name);
    } catch (error) { toast(error.message, true); }
  });
}

function openOrgCreate() {
  openDetail('НОВАЯ ОРГАНИЗАЦИЯ FORGEJO', 'Создать организацию', `
    <form class="stack" id="org-create-form">
      <label>Имя организации (латиницей)</label>
      <input id="org-create-name" placeholder="my-org" required>
      <label>Полное название</label>
      <input id="org-create-full">
      <label>Описание</label>
      <input id="org-create-desc">
      <label>Видимость</label>
      <select id="org-create-visibility"><option value="private">private</option><option value="limited">limited</option><option value="public">public</option></select>
      <div class="detail-actions"><button class="btn primary" type="submit">Создать</button><button class="btn ghost" type="button" data-close-detail>Отмена</button></div>
    </form>`);
  $('#org-create-form').addEventListener('submit', async (event) => {
    event.preventDefault();
    try {
      const result = await api('/api/forgejo/orgs', {
        method: 'POST',
        body: {
          username: $('#org-create-name').value.trim(),
          full_name: $('#org-create-full').value,
          description: $('#org-create-desc').value,
          visibility: $('#org-create-visibility').value,
        },
      });
      toast(`Организация ${result.username || ''} создана`);
      await render();
      openForgejoOrg(result.username);
    } catch (error) { toast(error.message, true); }
  });
}

async function openForgejoOrg(name) {
  openDetail('ОРГАНИЗАЦИЯ FORGEJO', name, '<div class="skeleton"></div>');
  try {
    const data = await api(`/api/forgejo/orgs/${encodeURIComponent(name)}`);
    const org = data.org || {};
    const members = (data.members || []).map((member) => `
      <div class="revision">
        <span class="tag mono">${esc(member.login)}</span><span style="flex:1">${esc(member.full_name || '')}</span>
        <button class="btn small ghost" type="button" data-org-remove-member="${esc(member.login)}">Исключить</button>
      </div>`).join('') || '<p class="muted small">Участников не видно.</p>';
    const teams = (data.teams || []).map((team) => `
      <div class="revision" style="flex-wrap:wrap">
        <span class="tag mono">#${esc(team.id)}</span><strong>${esc(team.name)}</strong>
        <span class="tag">${esc(team.permission || '')}</span>
        <span style="flex:1"></span>
        <input placeholder="логин" data-team-user="${esc(team.id)}" style="width:120px;padding:5px 8px">
        <button class="btn small" type="button" data-team-add="${esc(team.id)}">＋ Участник</button>
        <button class="btn small ghost" type="button" data-team-remove="${esc(team.id)}">− Участник</button>
        <button class="btn small ghost" type="button" data-team-delete="${esc(team.id)}">Удалить</button>
      </div>`).join('') || '<p class="muted small">Команд нет.</p>';
    const repos = (data.repos || []).map((repo) => `
      <div class="revision">
        <span class="tag mono">${esc(repo.full_name)}</span><span style="flex:1">${esc(repo.description || '')}</span>
        <button class="btn small ghost" type="button" data-open-repo="${esc(repo.full_name)}">Открыть</button>
      </div>`).join('') || '<p class="muted small">Репозиториев в организации нет.</p>';
    $('#detail-body').innerHTML = `
      <div class="tag-row">
        <span class="badge cat-decision">организация</span>
        <span class="tag">${esc(org.visibility || '')}</span>
        <span class="tag">участников ${(data.members || []).length}</span>
        <span class="tag">команд ${(data.teams || []).length}</span>
      </div>
      ${org.full_name || org.description ? `<div class="block"><h4>ОПИСАНИЕ</h4><p>${esc(org.full_name || '')}${org.full_name && org.description ? ' — ' : ''}${esc(org.description || '')}</p></div>` : ''}
      <div class="detail-actions">
        <button class="btn small" type="button" data-org-edit="${esc(name)}">Изменить</button>
        <button class="btn small" type="button" data-org-rename="${esc(name)}">Переименовать</button>
        <button class="btn small" type="button" data-new-repo-org="${esc(name)}">＋ Репозиторий</button>
        <button class="btn small danger" type="button" data-org-delete="${esc(name)}">Удалить организацию</button>
      </div>
      <div class="block"><h4>УЧАСТНИКИ</h4><div class="revisions">${members}</div></div>
      <div class="block"><h4>КОМАНДЫ</h4><div class="revisions">${teams}</div>
        <form class="stack" id="team-create-form" style="margin-top:10px">
          <div class="input-row"><input id="team-create-name" placeholder="новая команда" required><select id="team-create-permission" style="width:auto"><option value="write">write</option><option value="read">read</option><option value="admin">admin</option></select><button class="btn small primary" type="submit">Создать команду</button></div>
        </form>
      </div>
      <div class="block"><h4>РЕПОЗИТОРИИ</h4><div class="revisions">${repos}</div></div>`;
    const root = $('#detail-body');
    $('[data-org-edit]', root)?.addEventListener('click', () => openOrgEdit(name, org));
    $('[data-org-rename]', root)?.addEventListener('click', () => openOrgRename(name));
    $('[data-new-repo-org]', root)?.addEventListener('click', () => openRepoCreate(name));
    $('[data-org-delete]', root)?.addEventListener('click', async () => {
      if (!confirm(`Удалить организацию ${name}? Это разрушительная операция.`)) return;
      try {
        await api(`/api/forgejo/orgs/${encodeURIComponent(name)}`, { method: 'DELETE' });
        toast('Организация удалена');
        closeDetail();
        await render();
      } catch (error) { toast(error.message, true); }
    });
    $$('[data-org-remove-member]', root).forEach((button) => button.addEventListener('click', async () => {
      if (!confirm(`Исключить ${button.dataset.orgRemoveMember} из организации?`)) return;
      try {
        await api(`/api/forgejo/orgs/${encodeURIComponent(name)}/members/${encodeURIComponent(button.dataset.orgRemoveMember)}`, { method: 'DELETE' });
        toast('Участник исключён');
        openForgejoOrg(name);
      } catch (error) { toast(error.message, true); }
    }));
    $$('[data-team-delete]', root).forEach((button) => button.addEventListener('click', async () => {
      if (!confirm(`Удалить команду #${button.dataset.teamDelete}?`)) return;
      try {
        await api(`/api/forgejo/teams/${button.dataset.teamDelete}`, { method: 'DELETE' });
        toast('Команда удалена');
        openForgejoOrg(name);
      } catch (error) { toast(error.message, true); }
    }));
    $$('[data-team-add]', root).forEach((button) => button.addEventListener('click', async () => {
      const input = root.querySelector(`[data-team-user="${button.dataset.teamAdd}"]`);
      const username = input?.value.trim();
      if (!username) { toast('Впиши логин участника', true); return; }
      try {
        await api(`/api/forgejo/teams/${button.dataset.teamAdd}/members/${encodeURIComponent(username)}`, { method: 'PUT' });
        toast('Участник добавлен в команду');
        openForgejoOrg(name);
      } catch (error) { toast(error.message, true); }
    }));
    $$('[data-team-remove]', root).forEach((button) => button.addEventListener('click', async () => {
      const input = root.querySelector(`[data-team-user="${button.dataset.teamRemove}"]`);
      const username = input?.value.trim();
      if (!username) { toast('Впиши логин участника', true); return; }
      try {
        await api(`/api/forgejo/teams/${button.dataset.teamRemove}/members/${encodeURIComponent(username)}`, { method: 'DELETE' });
        toast('Участник убран из команды');
        openForgejoOrg(name);
      } catch (error) { toast(error.message, true); }
    }));
    $$('[data-open-repo]', root).forEach((button) => button.addEventListener('click', () => openForgejoRepo(button.dataset.openRepo)));
    $('#team-create-form').addEventListener('submit', async (event) => {
      event.preventDefault();
      try {
        await api(`/api/forgejo/orgs/${encodeURIComponent(name)}/teams`, {
          method: 'POST',
          body: { name: $('#team-create-name').value.trim(), permission: $('#team-create-permission').value },
        });
        toast('Команда создана');
        openForgejoOrg(name);
      } catch (error) { toast(error.message, true); }
    });
  } catch (error) { $('#detail-body').innerHTML = errorBox(error.message); }
}

function openOrgEdit(name, org) {
  openDetail('ИЗМЕНИТЬ ОРГАНИЗАЦИЮ', name, `
    <form class="stack" id="org-edit-form">
      <label>Полное название</label><input id="org-edit-full" value="${esc(org.full_name || '')}">
      <label>Описание</label><input id="org-edit-desc" value="${esc(org.description || '')}">
      <label>Видимость</label><select id="org-edit-visibility">${['private', 'limited', 'public'].map((v) => `<option value="${v}" ${v === (org.visibility || 'private') ? 'selected' : ''}>${v}</option>`).join('')}</select>
      <div class="detail-actions"><button class="btn primary" type="submit">Сохранить</button><button class="btn ghost" type="button" data-close-detail>Отмена</button></div>
    </form>`);
  $('#org-edit-form').addEventListener('submit', async (event) => {
    event.preventDefault();
    try {
      await api(`/api/forgejo/orgs/${encodeURIComponent(name)}`, { method: 'PATCH', body: { full_name: $('#org-edit-full').value, description: $('#org-edit-desc').value, visibility: $('#org-edit-visibility').value } });
      toast('Организация обновлена');
      openForgejoOrg(name);
    } catch (error) { toast(error.message, true); }
  });
}

function openOrgRename(name) {
  openDetail('ПЕРЕИМЕНОВАТЬ ОРГАНИЗАЦИЮ', name, `
    <form class="stack" id="org-rename-form">
      <label>Новое имя</label><input id="org-rename-name" value="${esc(name)}" required>
      <div class="detail-actions"><button class="btn primary" type="submit">Переименовать</button><button class="btn ghost" type="button" data-close-detail>Отмена</button></div>
    </form>`);
  $('#org-rename-form').addEventListener('submit', async (event) => {
    event.preventDefault();
    const next = $('#org-rename-name').value.trim();
    try {
      await api(`/api/forgejo/orgs/${encodeURIComponent(name)}/rename`, { method: 'POST', body: { new_name: next } });
      toast('Организация переименована');
      await render();
      openForgejoOrg(next);
    } catch (error) { toast(error.message, true); }
  });
}

function issueRows(items) {
  if (!items || !items.length) return '<p class="muted small">Нет открытых элементов.</p>';
  return `<div class="revisions">${items.map((item) => `
    <div class="revision" style="align-items:flex-start">
      <span class="tag mono">#${esc(item.number ?? '')}</span>
      <span style="flex:1"><a href="${esc(item.html_url || '#')}" target="_blank" rel="noopener" style="color:var(--text)">${esc(item.title || '')}</a>${item.labels && item.labels.length ? ` ${item.labels.map((l) => `<span class="tag">${esc(l)}</span>`).join(' ')}` : ''}</span>
    </div>`).join('')}</div>`;
}

async function openForgejoRepo(fullName) {
  const [owner, repo] = String(fullName || '').split('/');
  if (!owner || !repo) return;
  openDetail('FORGEJO', fullName, '<div class="skeleton"></div>');
  try {
    const data = await api(`/api/forgejo/repos/${encodeURIComponent(owner)}/${encodeURIComponent(repo)}`);
    const info = data.repo || {};
    const actions = (data.actions || []).map((task) => `<div class="revision"><span class="tag">${esc(task.status || '')}${task.conclusion ? ` · ${esc(task.conclusion)}` : ''}</span><span style="flex:1">${esc(task.title || task.name || '')}</span><a href="${esc(task.html_url || '#')}" target="_blank" rel="noopener">↗</a></div>`).join('');
    const commits = (data.commits || []).map((commit) => `<div class="revision"><span class="tag mono">${esc(commit.sha || '')}</span><span style="flex:1">${esc(commit.message || '')}</span><span>${esc(commit.author || '')}</span></div>`).join('');
    const branches = (data.branches || []).map((branch) => `
      <div class="revision">
        <span class="tag mono">${esc(branch.name)}</span>
        <span style="flex:1">${esc(branch.commit?.message || '')}</span>
        ${branch.protected ? '<span class="tag">защищена</span>' : `<button class="btn small ghost" type="button" data-branch-delete="${esc(branch.name)}">Удалить</button>`}
      </div>`).join('') || '<p class="muted small">Веток нет.</p>';
    const collaborators = (data.collaborators || []).map((collab) => `
      <div class="revision">
        <span class="tag mono">${esc(collab.login)}</span><span style="flex:1">${esc(collab.full_name || '')}</span>
        <button class="btn small ghost" type="button" data-collab-remove="${esc(collab.login)}">Убрать</button>
      </div>`).join('') || '<p class="muted small">Соавторов нет.</p>';
    state.forgejoRepo = info;
    state.forgejoRepoFull = fullName;
    $('#detail-body').innerHTML = `
      <div class="tag-row">
        <span class="badge ${info.private ? 'cat-context' : 'cat-decision'}">${info.private ? 'private' : 'public'}</span>
        ${info.archived ? '<span class="badge cat-bug">архив</span>' : ''}
        ${info.project ? `<span class="badge cat-summary">проект ${esc(info.project)}</span>` : ''}
        <span class="tag">задач ${esc(info.open_issues_count ?? 0)}</span>
        <span class="tag">PR ${esc(info.open_pr_counter ?? 0)}</span>
        <a class="btn small" href="${esc(info.html_url || '#')}" target="_blank" rel="noopener">Открыть в Forgejo ↗</a>
      </div>
      <div class="detail-actions">
        <button class="btn small" type="button" data-repo-edit>Изменить / переименовать</button>
        <button class="btn small" type="button" data-repo-transfer>Перенести владельцу</button>
        <button class="btn small" type="button" data-repo-fork>Форкнуть</button>
        <button class="btn small danger" type="button" data-repo-delete>Удалить репозиторий</button>
      </div>
      ${info.description ? `<div class="block"><h4>ОПИСАНИЕ</h4><p>${esc(info.description)}</p></div>` : ''}
      <div class="block"><h4>ЗАДАЧИ</h4>${issueRows(data.issues)}</div>
      <div class="block"><h4>PULL REQUESTS</h4>${issueRows(data.pulls)}</div>
      <div class="block"><h4>ВЕТКИ</h4><div class="revisions">${branches}</div>
        <form class="stack" id="branch-create-form" style="margin-top:10px">
          <div class="input-row"><input id="branch-new-name" placeholder="новая ветка" required><input id="branch-from" placeholder="от ветки (необяз.)" style="width:150px"><button class="btn small primary" type="submit">Создать ветку</button></div>
        </form>
      </div>
      <div class="block"><h4>СОАВТОРЫ</h4><div class="revisions">${collaborators}</div>
        <form class="stack" id="collab-add-form" style="margin-top:10px">
          <div class="input-row"><input id="collab-username" placeholder="логин" required><select id="collab-permission" style="width:auto"><option value="write">write</option><option value="read">read</option><option value="admin">admin</option></select><button class="btn small" type="submit">Добавить соавтора</button></div>
        </form>
      </div>
      ${commits ? `<div class="block"><h4>ПОСЛЕДНИЕ КОММИТЫ</h4><div class="revisions">${commits}</div></div>` : ''}
      ${actions ? `<div class="block"><h4>ACTIONS</h4><div class="revisions">${actions}</div></div>` : ''}
      <div class="block">
        <h4>НОВАЯ ЗАДАЧА</h4>
        <form class="stack" id="forgejo-issue-form">
          <input id="forgejo-issue-title" placeholder="Заголовок задачи" required>
          <textarea id="forgejo-issue-body" placeholder="Описание (Markdown)" style="min-height:90px"></textarea>
          <div class="detail-actions"><button class="btn primary" type="submit">Создать задачу</button><button class="btn ghost" type="button" data-close-detail>Закрыть</button></div>
        </form>
      </div>`;
    const [owner, repoName] = fullName.split('/');
    const root = $('#detail-body');
    $('[data-repo-edit]', root).addEventListener('click', () => openRepoEdit(fullName, info));
    $('[data-repo-transfer]', root).addEventListener('click', () => openRepoTransfer(fullName, owner));
    $('[data-repo-fork]', root).addEventListener('click', () => openRepoFork(fullName));
    $('[data-repo-delete]', root).addEventListener('click', async () => {
      if (!confirm(`Удалить репозиторий ${fullName}? Операция необратима.`)) return;
      try {
        await api(`/api/forgejo/repos/${encodeURIComponent(owner)}/${encodeURIComponent(repoName)}`, { method: 'DELETE' });
        toast('Репозиторий удалён');
        closeDetail();
        await render();
      } catch (error) { toast(error.message, true); }
    });
    $$('[data-branch-delete]', root).forEach((button) => button.addEventListener('click', async () => {
      if (!confirm(`Удалить ветку ${button.dataset.branchDelete}?`)) return;
      try {
        await api(`/api/forgejo/repos/${encodeURIComponent(owner)}/${encodeURIComponent(repoName)}/branches/${encodeURIComponent(button.dataset.branchDelete)}`, { method: 'DELETE' });
        toast('Ветка удалена');
        openForgejoRepo(fullName);
      } catch (error) { toast(error.message, true); }
    }));
    $$('[data-collab-remove]', root).forEach((button) => button.addEventListener('click', async () => {
      try {
        await api(`/api/forgejo/repos/${encodeURIComponent(owner)}/${encodeURIComponent(repoName)}/collaborators/${encodeURIComponent(button.dataset.collabRemove)}`, { method: 'DELETE' });
        toast('Соавтор убран');
        openForgejoRepo(fullName);
      } catch (error) { toast(error.message, true); }
    }));
    $('#branch-create-form').addEventListener('submit', async (event) => {
      event.preventDefault();
      try {
        await api(`/api/forgejo/repos/${encodeURIComponent(owner)}/${encodeURIComponent(repoName)}/branches`, { method: 'POST', body: { name: $('#branch-new-name').value.trim(), from: $('#branch-from').value.trim() || undefined } });
        toast('Ветка создана');
        openForgejoRepo(fullName);
      } catch (error) { toast(error.message, true); }
    });
    $('#collab-add-form').addEventListener('submit', async (event) => {
      event.preventDefault();
      const username = $('#collab-username').value.trim();
      if (!username) return;
      try {
        await api(`/api/forgejo/repos/${encodeURIComponent(owner)}/${encodeURIComponent(repoName)}/collaborators/${encodeURIComponent(username)}`, { method: 'PUT', body: { permission: $('#collab-permission').value } });
        toast('Соавтор добавлен');
        openForgejoRepo(fullName);
      } catch (error) { toast(error.message, true); }
    });
    const form = $('#forgejo-issue-form');
    form.addEventListener('submit', async (event) => {
      event.preventDefault();
      const title = $('#forgejo-issue-title').value.trim();
      if (!title) return;
      try {
        await api('/api/forgejo/issues', { method: 'POST', body: { repo: fullName, title, body: $('#forgejo-issue-body').value } });
        toast('Задача создана в Forgejo');
        openForgejoRepo(fullName);
      } catch (error) { toast(error.message, true); }
    });
  } catch (error) {
    $('#detail-body').innerHTML = errorBox(error.message);
  }
}

/* ---------- Forgejo management forms ---------- */

function openRepoEdit(fullName, info) {
  const repoName = (fullName || '').split('/')[1] || '';
  openDetail('ИЗМЕНИТЬ РЕПОЗИТОРИЙ', fullName, `
    <form class="stack" id="repo-edit-form">
      <label>Имя (переименование)</label><input id="repo-edit-name" value="${esc(repoName)}" required>
      <label>Описание</label><input id="repo-edit-desc" value="${esc(info.description || '')}">
      <label>Ветка по умолчанию</label><input id="repo-edit-branch" value="${esc(info.default_branch || 'main')}">
      <label class="check"><input type="checkbox" id="repo-edit-private" ${info.private ? 'checked' : ''}> Приватный</label>
      <label class="check"><input type="checkbox" id="repo-edit-archived" ${info.archived ? 'checked' : ''}> В архиве</label>
      <div class="detail-actions"><button class="btn primary" type="submit">Сохранить</button><button class="btn ghost" type="button" data-close-detail>Отмена</button></div>
    </form>`);
  $('#repo-edit-form').addEventListener('submit', async (event) => {
    event.preventDefault();
    const [owner] = fullName.split('/');
    const nextName = $('#repo-edit-name').value.trim();
    try {
      await api(`/api/forgejo/repos/${encodeURIComponent(owner)}/${encodeURIComponent(repoName)}`, {
        method: 'PATCH',
        body: {
          name: nextName,
          description: $('#repo-edit-desc').value,
          default_branch: $('#repo-edit-branch').value.trim() || 'main',
          private: $('#repo-edit-private').checked,
          archived: $('#repo-edit-archived').checked,
        },
      });
      toast('Репозиторий обновлён');
      await render();
      openForgejoRepo(`${owner}/${nextName}`);
    } catch (error) { toast(error.message, true); }
  });
}

function openRepoTransfer(fullName, currentOwner) {
  const options = [state.me?.machine ? '' : '', ...state.forgejoOrgs.map((org) => org.username)].filter((v, i, arr) => v !== '' && arr.indexOf(v) === i);
  openDetail('ПЕРЕНЕСТИ РЕПОЗИТОРИЙ', fullName, `
    <form class="stack" id="repo-transfer-form">
      <p class="muted small">Текущий владелец: <code>${esc(currentOwner)}</code>. Новый владелец может быть пользователем или организацией.</p>
      <label>Новый владелец</label>
      <input id="repo-transfer-owner" list="repo-transfer-orgs" placeholder="организация или пользователь" required>
      <datalist id="repo-transfer-orgs">${options.map((name) => `<option value="${esc(name)}"></option>`).join('')}</datalist>
      <div class="detail-actions"><button class="btn primary" type="submit">Перенести</button><button class="btn ghost" type="button" data-close-detail>Отмена</button></div>
    </form>`);
  $('#repo-transfer-form').addEventListener('submit', async (event) => {
    event.preventDefault();
    const target = $('#repo-transfer-owner').value.trim();
    if (!target) return;
    try {
      await api(`/api/forgejo/repos/${fullName.split('/').map(encodeURIComponent).join('/')}/transfer`, {
        method: 'POST',
        body: { new_owner: target },
      });
      toast(`Репозиторий перенесён: ${target}`);
      closeDetail();
      await render();
    } catch (error) { toast(error.message, true); }
  });
}

function openRepoFork(fullName) {
  const orgs = state.forgejoOrgs.map((org) => `<option value="${esc(org.username)}">${esc(org.username)}</option>`).join('');
  openDetail('ФОРК РЕПОЗИТОРИЯ', fullName, `
    <form class="stack" id="repo-fork-form">
      <label>Организация (необязательно)</label>
      <select id="repo-fork-org"><option value="">— личный аккаунт —</option>${orgs}</select>
      <label>Имя форка (необязательно)</label>
      <input id="repo-fork-name" placeholder="по умолчанию как у исходного">
      <div class="detail-actions"><button class="btn primary" type="submit">Создать форк</button><button class="btn ghost" type="button" data-close-detail>Отмена</button></div>
    </form>`);
  $('#repo-fork-form').addEventListener('submit', async (event) => {
    event.preventDefault();
    try {
      const fork = await api(`/api/forgejo/repos/${fullName.split('/').map(encodeURIComponent).join('/')}/fork`, {
        method: 'POST',
        body: { organization: $('#repo-fork-org').value || undefined, name: $('#repo-fork-name').value.trim() || undefined },
      });
      toast(`Форк ${fork.full_name || ''} создан`);
      await render();
      if (fork.full_name) openForgejoRepo(fork.full_name);
    } catch (error) { toast(error.message, true); }
  });
}

/* ---------- archive view ---------- */

function archiveMetaLabel(m) {
  const kind = ARCHIVE_KINDS[m.archive_kind] || m.archive_kind || '';
  return [kind, m.archive_reason].filter(Boolean).join(' · ');
}

function archiveCard(m, action = '', index = 0) {
  const tags = (m.tags || []).slice(0, 3).map((tag) => `<span class="tag">#${esc(tag)}</span>`).join('');
  return `
    <article class="card mem-card archived"${stagger(index)} data-archive-open="${esc(m.id)}" tabindex="0" role="button">
      <div class="mem-top">
        <span class="badge ${catClass(m.category)}">${esc(catLabel(m.category))}</span>
        <span class="tag">${esc(m.project)}</span>
        <span class="score">${esc(when(m.updated_at))}</span>
      </div>
      <h3 class="mem-title">${esc(m.title)}</h3>
      <p class="mem-what">${esc(m.what)}</p>
      <div class="mem-meta"><span class="tag">${esc(archiveMetaLabel(m))}</span>${tags}</div>
      ${action}
    </article>`;
}

async function viewArchive() {
  const data = await api('/api/archive?limit=120');
  $('#nav-archive-count').textContent = data.archived_total || '';
  const summaries = data.summaries || [];
  const archived = data.archived || [];
  const standalone = data.standalone || [];
  const byKind = data.by_kind || {};
  const kindChips = Object.entries(ARCHIVE_KINDS)
    .filter(([key]) => byKind[key])
    .map(([key, label]) => `<span class="badge ${key === 'invalidated' ? 'cat-bug' : key === 'summary' ? 'cat-summary' : 'cat-context'}">${esc(label)} · ${esc(byKind[key])}</span>`)
    .join('');
  const summaryCards = summaries.map(({ summary, covers, covers_count, missing_covers }, index) => `
    <article class="card archive-summary"${stagger(index)}>
      <div class="mem-top">
        <span class="badge cat-summary">итог архива</span>
        <span class="tag">${esc(summary.project)}</span>
        <span class="score">${esc(when(summary.updated_at))}</span>
      </div>
      <h3 class="mem-title" style="cursor:pointer" data-archive-open="${esc(summary.id)}">${esc(summary.title)}</h3>
      <p class="mem-what">${esc(summary.what)}</p>
      ${summary.why ? `<p class="muted small">Почему: ${esc(summary.why)}</p>` : ''}
      <div class="tag-row" style="margin:8px 0">
        <span class="tag">свёрнуто записей: ${esc(covers_count ?? covers.length)}</span>
        <span class="tag mono">${esc(summary.id.slice(0, 8))}</span>
        <button class="btn small" type="button" data-archive-open="${esc(summary.id)}">Открыть итог</button>
      </div>
      ${(missing_covers || []).length ? `<p class="muted small">Потеряны связи: ${missing_covers.map(esc).join(', ')}</p>` : ''}
      ${covers.length ? `<div class="revisions">${covers.map((cover) => `
        <div class="revision" style="align-items:flex-start">
          <span class="badge ${catClass(cover.category)}">${esc(catLabel(cover.category))}</span>
          <span style="flex:1"><strong style="color:var(--text)">${esc(cover.title)}</strong><br><span class="muted small">${esc(archiveMetaLabel(cover))}</span></span>
          <button class="btn small ghost" type="button" data-archive-open="${esc(cover.id)}">Открыть</button>
        </div>`).join('')}</div>` : '<p class="muted small">В этом итоге пока нет записей.</p>'}
    </article>`).join('');
  const standaloneCards = standalone.map((m, index) => archiveCard(m, '', index)).join('');
  const archivedCards = archived.map((m, index) => archiveCard(m, m.archive_target ? `<div class="detail-actions"><button class="btn small" type="button" data-archive-target="${esc(m.archive_target)}">Связанная запись →</button></div>` : '', index)).join('');
  return `
    <section class="section-head">
      <div>
        <h2>Архив памяти</h2>
        <p>Итоги сворачивают завершённые проекты и этапы; исходники остаются в архиве, связаны с итогом и историей ревизий. Восстановление исходной записи помечает неполный итог как утративший полноту.</p>
      </div>
      <button class="btn" type="button" data-refresh-archive>Обновить</button>
    </section>
    <div class="stats-row">
      <div class="stat hot"><strong>${summaries.length}</strong><span>активных итогов</span></div>
      <div class="stat"><strong>${data.archived_total ?? archived.length}</strong><span>записей в архиве</span></div>
      <div class="stat"><strong>${standalone.length}</strong><span>без итога</span></div>
    </div>
    ${kindChips ? `<div class="tag-row" style="margin-bottom:18px">${kindChips}</div>` : ''}
    <section class="section-head"><div><h2 style="font-size:20px">Итоги архива</h2><p>Один активный итог на проект; новый итог заменяет прежний.</p></div></section>
    ${summaryCards ? `<div class="cards">${summaryCards}</div>` : '<div class="empty"><strong>Итогов пока нет</strong><span>Закрой проект или этап через memory_archive_summary: один связный итог с covers вместо груды устаревших карточек.</span></div>'}
    ${standaloneCards ? `<section class="section-head" style="margin-top:26px"><div><h2 style="font-size:20px">Архив без итога</h2><p>Ручные архивации и старые записи без итогового поста — кандидаты на сворачивание или разбор.</p></div></section><div class="cards grid-2">${standaloneCards}</div>` : ''}
    <section class="section-head" style="margin-top:26px"><div><h2 style="font-size:20px">Последние архивные записи</h2><p>Все archived-записи с причиной, видом архивации и ссылкой на связанную запись.</p></div></section>
    ${archivedCards ? `<div class="cards grid-2">${archivedCards}</div>` : '<div class="empty"><strong>Архив пуст</strong><span>Здесь появятся свёрнутые записи и итоговые посты.</span></div>'}`;
}

function bindArchiveView() {
  const refresh = $('[data-refresh-archive]', $('#view'));
  if (refresh) refresh.addEventListener('click', () => render());
  $$('[data-archive-target]', $('#view')).forEach((button) => button.addEventListener('click', (event) => {
    event.stopPropagation();
    openMemory(button.dataset.archiveTarget);
  }));
  $$('[data-archive-open]', $('#view')).forEach((el) => {
    if (el.tagName === 'BUTTON' && el.closest('[data-archive-open]') !== el) return;
    const open = (event) => { event.stopPropagation(); openMemory(el.dataset.archiveOpen); };
    el.addEventListener('click', open);
    el.addEventListener('keydown', (event) => { if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); open(event); } });
  });
}

/* ---------- tidy view ---------- */

function tidyItem(m, action) {
  const tags = (m.tags || []).slice(0, 3).map((tag) => `<span class="tag">#${esc(tag)}</span>`).join('');
  return `
    <div class="card tidy-item">
      <div class="mem-top"><span class="badge ${catClass(m.category)}">${esc(catLabel(m.category))}</span><span class="tag">${esc(m.project)}</span><span class="score">${esc(when(m.updated_at))}</span></div>
      <div class="mem-title memory-open" data-memory-open="${esc(m.id)}" role="button" tabindex="0" style="cursor:pointer">${esc(m.title)}</div>
      <p class="mem-what">${esc(m.what)}</p>
      <div class="mem-meta">${tags}<span class="mono">${esc(m.id.slice(0, 8))}</span></div>
      ${action || ''}
    </div>`;
}

async function viewTidy() {
  const data = await api('/api/attention?limit=30');
  const duplicates = data.duplicates || [];
  const oldState = data.old_state || [];
  const unused = data.unused || [];
  $('#nav-tidy-count').textContent = duplicates.length + oldState.length + unused.length || '';

  const pairCards = duplicates.map((pair) => `
    <article class="card tidy-pair">
      <div class="mem-top"><span class="badge cat-summary">похожи · ${esc(Math.round(pair.similarity * 1000) / 1000)}</span><span class="tag">${esc(pair.a.project)}</span></div>
      <div class="tidy-two">
        ${tidyItem(pair.a)}
        ${tidyItem(pair.b)}
      </div>
      <div class="editor-actions">
        <button class="btn primary small" type="button" data-merge-keep="${esc(pair.a.id)}" data-merge-drop="${esc(pair.b.id)}">Оставить первую</button>
        <button class="btn primary small" type="button" data-merge-keep="${esc(pair.b.id)}" data-merge-drop="${esc(pair.a.id)}">Оставить вторую</button>
        <button class="btn small ghost" type="button" data-not-dupe="${esc(pair.a.id)}" data-not-dupe-b="${esc(pair.b.id)}">Это разные записи</button>
      </div>
    </article>`).join('');

  const stateList = oldState.map((m) => tidyItem(m, `<div class="editor-actions"><button class="btn small" type="button" data-reviewed="${esc(m.id)}">Проверено, всё ещё верно</button></div>`)).join('');
  const unusedList = unused.map((m) => tidyItem(m, `<div class="editor-actions"><button class="btn small" type="button" data-reviewed="${esc(m.id)}">Проверено, нужна</button></div>`)).join('');

  return `
    <section class="section-head">
      <div>
        <h2>Библиотекарь памяти</h2>
        <p>Нейросеть здесь только измеряет смысловую близость; порядок предлагает детерминированный сервис. Любое слияние и архивация обратимы через историю ревизий.</p>
      </div>
      <button class="btn" type="button" data-refresh-tidy>Проверить снова</button>
    </section>
    <div class="stats-row">
      <div class="stat hot"><strong>${duplicates.length}</strong><span>похожих пар</span></div>
      <div class="stat"><strong>${oldState.length}</strong><span>устаревших состояний</span></div>
      <div class="stat"><strong>${unused.length}</strong><span>неиспользованных записей</span></div>
    </div>
    ${pairCards ? `<section class="section-head"><div><h2 style="font-size:20px">Похожие записи</h2><p>Совпадает смысл: реши, объединить в одну или пометить как разные.</p></div></section><div class="cards">${pairCards}</div>` : ''}
    ${stateList ? `<section class="section-head" style="margin-top:26px"><div><h2 style="font-size:20px">Устаревшие состояния</h2><p>Записи project_state и active_work не обновлялись больше 30 дней.</p></div></section><div class="cards grid-2">${stateList}</div>` : ''}
    ${unusedList ? `<section class="section-head" style="margin-top:26px"><div><h2 style="font-size:20px">Ни разу не пригодились</h2><p>Записи старше 30 дней без единого открытия в поиске и контексте.</p></div></section><div class="cards grid-2">${unusedList}</div>` : ''}
    ${!duplicates.length && !oldState.length && !unused.length ? `<div class="empty"><strong>В памяти порядок</strong><span>Похожих пар, устаревших состояний и неиспользованных записей сейчас нет.</span></div>` : ''}`;
}

function bindTidyView() {
  const refresh = $('[data-refresh-tidy]', $('#view'));
  if (refresh) refresh.addEventListener('click', () => render());
  $$('[data-memory-open]', $('#view')).forEach((el) => {
    const open = () => openMemory(el.dataset.memoryOpen);
    el.addEventListener('click', open);
    el.addEventListener('keydown', (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); open(); } });
  });
  $$('[data-merge-keep]', $('#view')).forEach((button) => {
    button.addEventListener('click', async () => {
      button.disabled = true;
      try {
        await api('/api/memories/merge', { method: 'POST', body: { keep: button.dataset.mergeKeep, drop: button.dataset.mergeDrop, reason: 'объединено через Порядок' } });
        toast('Записи объединены; дубль в архиве');
        await render();
      } catch (error) { toast(error.message, true); button.disabled = false; }
    });
  });
  $$('[data-not-dupe]', $('#view')).forEach((button) => {
    button.addEventListener('click', async () => {
      button.disabled = true;
      try {
        await api('/api/memories/not-duplicate', { method: 'POST', body: { a: button.dataset.notDupe, b: button.dataset.notDupeB } });
        toast('Отмечено как разные записи');
        await render();
      } catch (error) { toast(error.message, true); button.disabled = false; }
    });
  });
  $$('[data-reviewed]', $('#view')).forEach((button) => {
    button.addEventListener('click', async () => {
      button.disabled = true;
      try {
        await api('/api/memories/reviewed', { method: 'POST', body: { id: button.dataset.reviewed, note: 'проверено в вебе' } });
        toast('Запись отмечена проверенной');
        await render();
      } catch (error) { toast(error.message, true); button.disabled = false; }
    });
  });
}

/* ---------- feed view ---------- */

const KIND_LABEL = {
  'memory.created': 'создана запись', 'memory.updated': 'обновлена запись', 'memory.edited': 'правка записи',
  'memory.archived': 'в архив', 'memory.restored': 'из архива', 'memory.deleted': 'удалена', 'memory.merged': 'объединены',
  'memory.reviewed': 'проверена', 'project.archived': 'проект в архив', 'project.restored': 'проект возвращён',
  'forgejo.repo.created': 'репозиторий создан', 'forgejo.repo.edited': 'репозиторий изменён',
  'forgejo.repo.deleted': 'репозиторий удалён', 'forgejo.repo.transferred': 'репозиторий перенесён',
  'forgejo.repo.forked': 'форк создан', 'forgejo.org.created': 'организация создана',
  'forgejo.org.edited': 'организация изменена', 'forgejo.org.renamed': 'организация переименована',
  'forgejo.org.deleted': 'организация удалена',
  'project.renamed': 'проект переименован', 'board.task': 'задача на доске', 'note.sent': 'записка',
  'session.started': 'сессия начата', 'session.ended': 'сессия завершена', 'rules.changed': 'правила изменены',
  'machine.enrolled': 'машина подключена', 'apps.published': 'каталог обновлён', 'memory.archived': 'в архив',
};

function feedListMarkup(events) {
  const items = events.map((event, index) => {
    const at = new Date(event.at * 1000).toLocaleString('ru-RU', { day: '2-digit', month: 'short', hour: '2-digit', minute: '2-digit' });
    const meta = [event.project, event.machine, event.actor].filter(Boolean).map(esc).join(' · ');
    const tone = event.kind.startsWith('note') || event.kind === 'board.task'
      ? 'cat-pattern'
      : event.kind.includes('archiv') || event.kind.includes('deleted')
        ? 'cat-bug'
        : 'cat-decision';
    return `
      <div class="feed-item card"${stagger(index)}>
        <span class="feed-time">${esc(at)}</span>
        <div class="feed-body">
          <div class="mem-top"><span class="badge ${tone}">${esc(KIND_LABEL[event.kind] || event.kind)}</span><span class="tag mono">${esc(event.kind)}</span></div>
          <div class="feed-title">${esc(event.title || '—')}</div>
          ${meta ? `<div class="muted small" style="margin-top:4px">${meta}</div>` : ''}
        </div>
      </div>`;
  }).join('');
  return items
    ? `<div class="feed-list">${items}</div>`
    : `<div class="empty"><strong>Событий пока нет</strong><span>Лента заполнится с первыми действиями агентов.</span></div>`;
}

async function viewFeed() {
  const data = await api('/api/events/feed?limit=160');
  const events = data.events || [];
  state.feedLatest = events.length ? events[0].id : null;
  return `
    <section class="section-head">
      <div>
        <h2>Что происходило в Очаге</h2>
        <p>Последние события: записи и их ревизии, архив, правила, доска, записки, подключение машин, каталог и Forgejo. Новые события приходят потоком сразу, без перезагрузки.</p>
      </div>
      <button class="btn" type="button" data-refresh-feed>Обновить</button>
    </section>
    <div id="feed-box">${feedListMarkup(events)}</div>`;
}

function stopEventStream() {
  state.feedStreamSeq += 1;
  if (state.eventAbort) {
    state.eventAbort.abort();
    state.eventAbort = null;
  }
  if (state.feedRefreshTimer) {
    clearTimeout(state.feedRefreshTimer);
    state.feedRefreshTimer = null;
  }
}

async function refreshFeedDom() {
  if (state.view !== 'feed') return;
  try {
    const data = await api('/api/events/feed?limit=160');
    const events = data.events || [];
    state.feedLatest = events.length ? events[0].id : null;
    const box = $('#feed-box');
    if (box && state.view === 'feed') box.innerHTML = feedListMarkup(events);
  } catch { /* повторим при следующем событии */ }
}

function scheduleFeedRefresh() {
  if (state.feedRefreshTimer) return;
  state.feedRefreshTimer = setTimeout(async () => {
    state.feedRefreshTimer = null;
    await refreshFeedDom();
  }, 500);
}

async function listenEvents(seq) {
  while (state.view === 'feed' && (state.token || state.autoAuth) && state.feedStreamSeq === seq) {
    const controller = new AbortController();
    state.eventAbort = controller;
    try {
      const headers = state.token ? { Authorization: `Bearer ${state.token}` } : {};
      const response = await fetch('/api/events', {
        headers,
        signal: controller.signal,
      });
      if (!response.ok || !response.body) throw new Error(`поток событий: ${response.status}`);
      const reader = response.body.getReader();
      const decoder = new TextDecoder();
      let buffer = '';
      for (;;) {
        const { value, done } = await reader.read();
        if (done) break;
        buffer += decoder.decode(value, { stream: true });
        let index;
        while ((index = buffer.indexOf('\n\n')) !== -1) {
          const frame = buffer.slice(0, index);
          buffer = buffer.slice(index + 2);
          const hasData = frame.split('\n').some((line) => line.startsWith('data:') && line.slice(5).trim());
          if (hasData) scheduleFeedRefresh();
        }
      }
    } catch (error) {
      if (error?.name === 'AbortError') return;
    }
    if (state.view !== 'feed' || state.feedStreamSeq !== seq) return;
    await new Promise((resolve) => setTimeout(resolve, 3000));
  }
}

function bindFeedView() {
  const refresh = $('[data-refresh-feed]', $('#view'));
  if (refresh) refresh.addEventListener('click', async () => {
    refresh.disabled = true;
    await refreshFeedDom();
    refresh.disabled = false;
  });
  stopEventStream();
  listenEvents(state.feedStreamSeq);
}

/* ---------- connect view ---------- */

function configSnippets(origin, token) {
  const opencode = JSON.stringify({
    mcp: {
      servers: {
        ochag: {
          type: 'remote',
          url: `${origin}/mcp`,
          oauth: false,
          headers: { Authorization: `Bearer ${token}` },
        },
      },
    },
  }, null, 2);
  const codex = `[mcp_servers.ochag]\nurl = "${origin}/mcp"\nhttp_headers = { Authorization = "Bearer ${token}" }\n`;
  const curl = `curl -s ${origin}/api/discover\ncurl -s -X POST ${origin}/api/enroll \\\n  -H 'Content-Type: application/json' \\\n  -d '{"machine":"icebook","platform":"linux x86_64"}'`;
  return { opencode, codex, curl };
}

async function viewConnect() {
  const me = state.me;
  const origin = location.origin;
  const webSession = Boolean(state.autoAuth) || me?.machine === 'umbrel-web';
  const snippets = configSnippets(origin, webSession ? '<токен машины>' : state.token);
  const sessionBlock = webSession
    ? `<div class="block hot">
          <h4>Вход через Umbrel</h4>
          <p class="muted small">Веб-центр уже авторизован обычным входом Umbrel. Отдельный токен для браузера не нужен. Для агентов создайте токен машины ниже или на странице «Машины и доступ».</p>
        </div>`
    : `<div class="block hot">
          <h4>Токен текущей сессии</h4>
          <code style="word-break:break-all">${esc(state.token)}</code>
        </div>
        <div class="editor-actions">
          <button class="btn" type="button" data-copy-text="${esc(state.token)}">Скопировать токен</button>
          <button class="btn ghost" type="button" id="connect-logout">Забыть на этом устройстве</button>
        </div>`;
  return `
    <section class="section-head">
      <div>
        <h2>Подключение агентов</h2>
        <p>Codex и OpenCode работают с Очагом через один MCP по адресу <code>${esc(origin)}/mcp</code>. Токен машины определяет её права; без токена доступны только discover и enroll.</p>
      </div>
    </section>
    <div class="connect-grid">
      <div class="card stack">
        <span class="eyebrow">ЭТА СЕССИЯ</span>
        <dl class="kv">
          <dt>Машина</dt><dd><strong>${esc(me?.machine || '—')}</strong></dd>
          <dt>Права</dt><dd>${esc(me?.scope || 'agent')}</dd>
          <dt>Сервер</dt><dd>Очаг ${esc(me?.version || '')}</dd>
          <dt>Поиск</dt><dd>${me?.semantic ? `смысловой · ${esc(me.model || '')}` : 'полнотекстовый (модель не загружена)'}</dd>
          <dt>MCP</dt><dd class="mono">${esc(origin)}/mcp</dd>
        </dl>
        ${sessionBlock}
      </div>

      <div class="card stack">
        <span class="eyebrow">CODEX · CHATGPT</span>
        <p class="muted small">Добавь блок в <code>~/.codex/config.toml</code> (или <code>%USERPROFILE%\\.codex\\config.toml</code>). Хуки и доска подключаются самим агентом через MCP.</p>
        <div class="copy-floating"><pre class="code-block" id="codex-snippet">${esc(snippets.codex)}</pre><button class="btn small copy-btn" type="button" data-copy="#codex-snippet">Копировать</button></div>
        <p class="muted small">OpenCode:</p>
        <div class="copy-floating"><pre class="code-block" id="opencode-snippet">${esc(snippets.opencode)}</pre><button class="btn small copy-btn" type="button" data-copy="#opencode-snippet">Копировать</button></div>
      </div>

      <div class="card stack">
        <span class="eyebrow">НОВАЯ МАШИНА</span>
        <p class="muted small">Сервер сам выдаст токен, если запрос пришёл из приватной сети (loopback, домашняя сеть, Tailscale). В режиме <code>code</code> понадобится общий код.</p>
        <form class="stack" id="connect-enroll-form">
          <label for="connect-machine">Имя машины</label>
          <div class="input-row"><input id="connect-machine" placeholder="icebook" autocomplete="off"><button class="btn primary" type="submit">Получить токен</button></div>
        </form>
        <div id="connect-enroll-result" hidden class="enroll-result"></div>
        <details class="block">
          <summary class="eyebrow" style="cursor:pointer">CURL ДЛЯ РУЧНОГО ПОДКЛЮЧЕНИЯ</summary>
          <pre class="code-block" id="curl-snippet" style="margin-top:10px">${esc(snippets.curl)}</pre>
          <button class="btn small" type="button" data-copy="#curl-snippet" style="margin-top:8px">Копировать curl</button>
        </details>
      </div>

      <div class="card stack">
        <span class="eyebrow">КАК ЭТО РАБОТАЕТ</span>
        <div class="block"><h4>1 · Представиться</h4><p>Агент подключается с токеном машины. При инициализации MCP сервер передаёт инструкции и определяет Codex/OpenCode по clientInfo, а OpenCode — по sessionID из <code>_meta</code>.</p></div>
        <div class="block"><h4>2 · Найти и сохранить</h4><p>Перед задачей — <code>memory_context</code>, перед записью — <code>memory_search</code>. Сервер строго проверяет стандарт и отклоняет лишнее, дубли и секреты.</p></div>
        <div class="block"><h4>3 · Свернуть проект</h4><p>Закрывая этап, агент пишет один итоговый пост <code>memory_archive_summary</code> с <code>covers</code>; исходники остаются в архиве и истории.</p></div>
      </div>
    </div>`;
}

function bindConnectView() {
  $('#connect-logout')?.addEventListener('click', () => logout());
  $$('[data-copy-text]', $('#view')).forEach((button) => {
    button.addEventListener('click', () => copyText(button.dataset.copyText));
  });
  $$('[data-copy]', $('#view')).forEach((button) => {
    button.addEventListener('click', () => {
      const source = document.querySelector(button.dataset.copy);
      if (source) copyText(source.textContent);
    });
  });
  const form = $('#connect-enroll-form');
  if (form) form.addEventListener('submit', async (event) => {
    event.preventDefault();
    const machine = $('#connect-machine').value.trim();
    if (!machine) return;
    const button = event.submitter || form.querySelector('button');
    button.disabled = true;
    try {
      const response = await fetch('/api/enroll', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ machine, platform: 'web' }),
      });
      const data = await response.json().catch(() => ({}));
      if (!response.ok) throw new Error(data.error || 'выдача недоступна');
      const box = $('#connect-enroll-result');
      box.hidden = false;
      box.innerHTML = `<strong>Токен для ${esc(data.machine)}</strong><span>Показывается один раз — скопируй в конфиг MCP.</span><code>${esc(data.token)}</code><button class="btn small" type="button" id="copy-new-token">Копировать токен</button>`;
      $('#copy-new-token').addEventListener('click', () => copyText(data.token));
    } catch (error) {
      toast(error.message, true);
    } finally {
      button.disabled = false;
    }
  });
}

async function copyText(text) {
  try {
    await navigator.clipboard.writeText(String(text));
    toast('Скопировано');
  } catch {
    const area = document.createElement('textarea');
    area.value = String(text);
    document.body.append(area);
    area.select();
    document.execCommand('copy');
    area.remove();
    toast('Скопировано');
  }
}

function logout() {
  state.token = '';
  state.me = null;
  stopEventStream();
  localStorage.removeItem('ochag-token');
  $('#search').value = '';
  state.query = '';
  $('#logout').hidden = true;
  closeDetail();
  setLive('', 'Нужен токен');
  showGate();
}

/* ---------- detail event delegation ---------- */

function bindDetail() {
  $('#detail-close').addEventListener('click', closeDetail);
  $('#scrim').addEventListener('click', () => {
    $('#sidebar').classList.remove('open');
    closeDetail();
    if ($('#detail').hidden) $('#scrim').hidden = true;
  });
  $('#detail-body').addEventListener('click', async (event) => {
    const openTarget = event.target.closest('[data-memory-open]');
    if (openTarget) {
      openMemory(openTarget.dataset.memoryOpen);
      return;
    }
    const close = event.target.closest('[data-close-detail]');
    if (close) { closeDetail(); return; }
    const restore = event.target.closest('[data-restore]');
    if (restore) {
      const id = restore.dataset.restore;
      restore.disabled = true;
      try {
        await api(`/api/memories/${encodeURIComponent(id)}/restore`, { method: 'POST' });
        toast('Запись возвращена из архива');
        const current = state.detailMemoryId || id;
        await loadMe();
        await render();
        openMemory(current);
      } catch (error) {
        toast(error.message, true);
        restore.disabled = false;
      }
      return;
    }
    const revert = event.target.closest('[data-memory-revert]');
    if (revert) {
      revert.disabled = true;
      const memoryId = revert.dataset.memoryId;
      try {
        await api(`/api/memories/${encodeURIComponent(memoryId)}/revert`, { method: 'POST', body: { revision: Number(revert.dataset.memoryRevert) } });
        toast('Версия записи восстановлена');
        await loadMe();
        await render();
        openMemory(memoryId);
      } catch (error) { toast(error.message, true); revert.disabled = false; }
      return;
    }
    const archive = event.target.closest('[data-memory-archive]');
    if (archive) {
      const reason = prompt('Причина архивации', 'устарело');
      if (reason === null) return;
      archive.disabled = true;
      try {
        await api(`/api/memories/${encodeURIComponent(archive.dataset.memoryArchive)}/archive`, { method: 'POST', body: { reason } });
        toast('Запись в архиве');
        await loadMe();
        await render();
        openMemory(archive.dataset.memoryArchive);
      } catch (error) { toast(error.message, true); archive.disabled = false; }
      return;
    }
    const edit = event.target.closest('[data-memory-edit]');
    if (edit) {
      const memory = state.detailMemory;
      if (memory && memory.id === edit.dataset.memoryEdit) openMemoryEdit(memory);
      else openMemory(edit.dataset.memoryEdit).then(() => state.detailMemory && openMemoryEdit(state.detailMemory));
      return;
    }
    const copy = event.target.closest('[data-copy-text]');
    if (copy) copyText(copy.dataset.copyText);
  });
}

/* ---------- routing & shell ---------- */

function setActiveNav() {
  $$('#nav a').forEach((link) => {
    const active = link.dataset.view === state.view;
    link.classList.toggle('active', active);
    if (active) link.setAttribute('aria-current', 'page');
    else link.removeAttribute('aria-current');
  });
  $('#view-title').textContent = STATUS_TITLE[state.view] || 'Очаг';
  $('#search').disabled = false;
  document.title = `${STATUS_TITLE[state.view] || 'Очаг'} — Очаг`;
}

function parseHash() {
  const raw = location.hash.replace(/^#\/?/, '');
  const view = raw.split('?')[0] || 'memory';
  state.view = STATUS_TITLE[view] ? view : 'memory';
}

let renderToken = 0;
async function render() {
  const token = ++renderToken;
  if (!state.token && !state.autoAuth) return;
  parseHash();
  if (state.view !== 'feed') stopEventStream();
  setActiveNav();
  const view = $('#view');
  view.innerHTML = `<div class="cards grid-3"><div class="skeleton"></div><div class="skeleton"></div><div class="skeleton"></div></div>`;
  try {
    let html = '';
    if (state.view === 'memory') html = await viewMemory();
    else if (state.view === 'archive') html = await viewArchive();
    else if (state.view === 'board') html = await viewBoard();
    else if (state.view === 'projects') html = await viewProjects();
    else if (state.view === 'rules') html = await viewRules();
    else if (state.view === 'apps') html = await viewApps();
    else if (state.view === 'access') html = await viewAccess();
    else if (state.view === 'forgejo') html = await viewForgejo();
    else if (state.view === 'connect') html = await viewConnect();
    else if (state.view === 'tidy') html = await viewTidy();
    else if (state.view === 'feed') html = await viewFeed();
    if (token !== renderToken) return;
    view.innerHTML = html;
    view.classList.remove('view-enter');
    void view.offsetWidth;
    view.classList.add('view-enter');
    animateCounts(view);
    if (state.view === 'memory') bindMemoryView();
    else if (state.view === 'archive') bindArchiveView();
    else if (state.view === 'board') bindBoardView();
    else if (state.view === 'projects') bindProjectsView();
    else if (state.view === 'rules') bindRulesView();
    else if (state.view === 'apps') bindAppsView();
    else if (state.view === 'access') bindAccessView();
    else if (state.view === 'forgejo') bindForgejoView();
    else if (state.view === 'connect') bindConnectView();
    else if (state.view === 'tidy') bindTidyView();
    else if (state.view === 'feed') bindFeedView();
  } catch (error) {
    if (token !== renderToken) return;
    view.innerHTML = errorBox(error.message);
  }
}

async function bootWorkspace() {
  await loadMe();
  await render();
}

function bindShell() {
  window.addEventListener('hashchange', () => render());
  if (!reducedMotion()) {
    let spotFrame = null;
    let spotCard = null;
    let spotEvent = null;
    document.addEventListener('pointermove', (event) => {
      if (event.pointerType && event.pointerType !== 'mouse') return;
      const card = event.target.closest?.('.card, .stat, .hero');
      if (!card) return;
      spotCard = card;
      spotEvent = event;
      if (spotFrame) return;
      spotFrame = requestAnimationFrame(() => {
        spotFrame = null;
        if (!spotCard || !spotEvent) return;
        const rect = spotCard.getBoundingClientRect();
        if (!rect.width || !rect.height) return;
        spotCard.style.setProperty('--mx', `${(((spotEvent.clientX - rect.left) / rect.width) * 100).toFixed(1)}%`);
        spotCard.style.setProperty('--my', `${(((spotEvent.clientY - rect.top) / rect.height) * 100).toFixed(1)}%`);
      });
    }, { passive: true });
  }
  $('#search-form').addEventListener('submit', (event) => {
    event.preventDefault();
    state.query = $('#search').value.trim();
    if (state.view !== 'memory') {
      location.hash = '#/memory';
      if (state.view === 'memory') render();
    } else {
      render();
    }
  });
  $('#search').addEventListener('search', () => {
    if (!$('#search').value) { state.query = ''; if (state.view === 'memory') render(); }
  });
  $('#menu-btn').addEventListener('click', () => {
    if ($('#gate').hidden === false) return;
    $('#sidebar').classList.toggle('open');
    $('#scrim').hidden = !$('#sidebar').classList.contains('open') && $('#detail').hidden;
  });
  $('#logout').addEventListener('click', logout);
  document.addEventListener('keydown', (event) => {
    if (event.key === 'Escape') {
      if (!$('#detail').hidden) closeDetail();
      else if ($('#sidebar').classList.contains('open')) {
        $('#sidebar').classList.remove('open');
        $('#scrim').hidden = true;
      }
      return;
    }
    if (event.key === '/' && !/^(INPUT|TEXTAREA|SELECT)$/.test(document.activeElement?.tagName || '')) {
      event.preventDefault();
      $('#search').focus();
    }
    const card = event.target.closest?.('.mem-card');
    if (card && (event.key === 'Enter' || event.key === ' ')) {
      event.preventDefault();
      openMemory(card.dataset.memory);
    }
  });
}

async function boot() {
  bindGate();
  bindDetail();
  bindShell();
  if (state.token) {
    try {
      hideGate();
      await bootWorkspace();
      return;
    } catch (error) {
      state.token = '';
      localStorage.removeItem('ochag-token');
      showGate(`Сохранённый токен не подошёл: ${error.message}`);
      return;
    }
  }
  try {
    const response = await fetch('/api/me');
    if (response.ok) {
      state.me = await response.json();
      state.autoAuth = true;
      hideGate();
      setLive('ok', 'Связь с Очагом');
      await bootWorkspace();
      $('#logout').hidden = true;
      return;
    }
  } catch { /* обычный вход по токену */ }
  setLive('', 'Нужен токен');
  showGate();
}

boot();
