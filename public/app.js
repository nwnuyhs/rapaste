(function () {
  const { t, copy } = window.RP;
  const $ = (id) => document.getElementById(id);
  const origin = location.origin;

  $('cli').textContent =
    '# paste a file (prints the URL)\n' +
    'curl --data-binary @main.rs "' + origin + '/api/paste?lang=rust"\n\n' +
    '# read it back as plain text\n' +
    'curl ' + origin + '/raw/<id>\n\n' +
    '# shorten a link\n' +
    'curl --data "https://github.com/anthropics/rattle" ' + origin + '/api/link';

  function tab(which) {
    const paste = which === 'paste';
    $('tab-paste').setAttribute('aria-selected', String(paste));
    $('tab-link').setAttribute('aria-selected', String(!paste));
    $('panel-paste').hidden = !paste;
    $('panel-link').hidden = paste;
    (paste ? $('content') : $('target')).focus();
    history.replaceState(null, '', paste ? location.pathname + location.search : '#link');
  }
  $('tab-paste').onclick = () => tab('paste');
  $('tab-link').onclick = () => tab('link');
  if (location.hash === '#link') tab('link');

  function saveKey(kind, id, key) {
    try {
      const all = JSON.parse(localStorage.getItem('rapaste-keys') || '{}');
      all[kind + ':' + id] = key;
      localStorage.setItem('rapaste-keys', JSON.stringify(all));
    } catch (_) {}
  }

  function showResult(box, data, kind, extra) {
    box.innerHTML = '';
    const row = document.createElement('div'); row.className = 'url';
    const input = document.createElement('input'); input.type = 'text'; input.readOnly = true; input.value = data.url;
    input.onclick = () => input.select();
    const c = document.createElement('button'); c.className = 'ghost'; c.textContent = t('copy'); c.onclick = () => copy(data.url);
    const o = document.createElement('a'); o.className = 'ghost'; o.textContent = t('open'); o.href = data.url; o.target = '_blank'; o.rel = 'noopener';
    o.style.cssText = 'text-decoration:none;padding:7px 12px;border:1px solid var(--line);border-radius:7px;color:var(--ink)';
    row.append(input, c, o);
    box.append(row);
    const p = document.createElement('p');
    p.textContent = t('expiresAt') + ': ' + window.RP.fmtTime(data.expires) + (extra ? ' · ' + extra : '');
    box.append(p);
    const d = document.createElement('p');
    const delUrl = origin + '/api/' + kind + '/' + data.id + '?key=' + data.delete;
    d.textContent = t('delKey') + ' curl -X DELETE "' + delUrl + '"';
    box.append(d);
    box.classList.add('show');
    saveKey(kind, data.id, data.delete);
    input.select();
  }

  async function post(path, body) {
    const r = await fetch(path, { method: 'POST', body, headers: { 'Content-Type': 'text/plain; charset=utf-8' } });
    const textBody = await r.text();
    if (!r.ok) throw new Error(r.status === 429 ? t('limitHit') : textBody.trim());
    return JSON.parse(textBody);
  }

  $('go-paste').onclick = async () => {
    const content = $('content').value;
    $('err-paste').textContent = '';
    if (!content.trim()) { $('err-paste').textContent = t('errEmpty'); return; }
    const q = new URLSearchParams({ lang: $('lang').value, expire: $('expire').value, format: 'json' });
    if ($('burn').checked) q.set('burn', '1');
    $('go-paste').disabled = true;
    try {
      const data = await post('/api/paste?' + q, content);
      showResult($('res-paste'), data, 'paste', $('burn').checked ? t('burnNote') : '');
    } catch (e) { $('err-paste').textContent = e.message; }
    $('go-paste').disabled = false;
  };

  $('go-link').onclick = async () => {
    const target = $('target').value.trim();
    $('err-link').textContent = '';
    if (!/^https?:\/\/\S+$/i.test(target)) { $('err-link').textContent = t('errUrl'); return; }
    const q = new URLSearchParams({ expire: $('link-expire').value, format: 'json' });
    const alias = $('alias').value.trim();
    if (alias) q.set('alias', alias);
    $('go-link').disabled = true;
    try {
      const data = await post('/api/link?' + q, target);
      showResult($('res-link'), data, 'link', '');
    } catch (e) { $('err-link').textContent = e.message; }
    $('go-link').disabled = false;
  };

  $('content').addEventListener('keydown', (e) => {
    if (e.key === 'Tab' && !e.shiftKey) {
      e.preventDefault();
      const el = e.target, s = el.selectionStart;
      el.setRangeText('    ', s, el.selectionEnd, 'end');
    }
    if ((e.ctrlKey || e.metaKey) && e.key === 'Enter') $('go-paste').click();
  });
  $('target').addEventListener('keydown', (e) => { if (e.key === 'Enter') $('go-link').click(); });
})();
