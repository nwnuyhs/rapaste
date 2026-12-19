// Shared helpers: language (zh / en by browser, ?lang= to switch), copy, toast.
(function () {
  const params = new URLSearchParams(location.search);
  const pick = params.get('hl') || localStorage.getItem('rapaste-hl') || ((navigator.language || '').toLowerCase().startsWith('zh') ? 'zh' : 'en');
  const lang = pick === 'zh' ? 'zh' : 'en';
  if (params.get('hl')) localStorage.setItem('rapaste-hl', lang);
  document.documentElement.lang = lang === 'zh' ? 'zh-CN' : 'en';

  const T = {
    en: {
      tagline: 'Rattle pastebin & URL shortener',
      title: 'Share text and code, or shorten a link',
      lede: 'Free, no sign-up. The backend is written in Anthropic\'s Rattle language.',
      tabPaste: 'Paste', tabLink: 'Short link',
      placeholder: 'Paste text or code here…',
      language: 'Syntax', expire: 'Expires', burn: 'Delete after first view',
      create: 'Create paste', shorten: 'Shorten',
      urlPh: 'https://example.com/a/very/long/link', alias: 'Custom alias (optional)', aliasPh: 'my-link',
      e600: '10 minutes', e3600: '1 hour', e86400: '1 day', e604800: '1 week', e2592000: '30 days', e0: 'Never',
      plain: 'Plain text',
      copy: 'Copy', copied: 'Copied', open: 'Open',
      delKey: 'Delete link (keep it private):',
      burnNote: 'This paste will be deleted after it is opened once.',
      expiresAt: 'Expires', never: 'never',
      viewRaw: 'Raw', copyAll: 'Copy all', wrap: 'Wrap lines', newPaste: 'New paste',
      lines: 'lines', created: 'Created',
      burned: 'This paste was set to delete after reading. It has now been deleted from the server; this is the only view.',
      notFound: 'Not found. It may have expired, been deleted, or (if it was a read-once paste) already been opened.',
      deleteBtn: 'Delete', deleted: 'Deleted.', confirmDel: 'Delete it now?',
      previewTitle: 'Where does this short link go?',
      previewGo: 'Continue to the link',
      previewNote: 'rapaste does not check links. Only continue if you trust the address.',
      cli: 'From the command line',
      f1t: 'Paste code from anywhere', f1: 'Syntax-free, line-numbered view; raw text URL for curl and scripts.',
      f2t: 'Short links with preview', f2: 'Add + to any short link to see where it goes before you click.',
      f3t: 'Read-once and expiry', f3: 'Pastes can delete themselves after one view; everything can expire.',
      about: 'About', github: 'GitHub', tutorial: 'Rattle tutorial',
      limitHit: 'Too many from your address. Try again in an hour.',
      errEmpty: 'Nothing to paste.', errUrl: 'Enter a link that starts with http:// or https://',
    },
    zh: {
      tagline: 'Rattle 版 Pastebin + 短链',
      title: '分享文本和代码，或者缩短链接',
      lede: '免费、无需注册。后端用 Anthropic 的 Rattle 语言编写。',
      tabPaste: '贴代码', tabLink: '短链接',
      placeholder: '在这里粘贴文本或代码…',
      language: '语言', expire: '有效期', burn: '阅后即焚（看一次就删除）',
      create: '生成链接', shorten: '生成短链',
      urlPh: 'https://example.com/很长很长的链接', alias: '自定义后缀（可选）', aliasPh: 'my-link',
      e600: '10 分钟', e3600: '1 小时', e86400: '1 天', e604800: '1 周', e2592000: '30 天', e0: '永久',
      plain: '纯文本',
      copy: '复制', copied: '已复制', open: '打开',
      delKey: '删除链接（请自己保存，不要分享）：',
      burnNote: '这条内容被打开一次后就会删除。',
      expiresAt: '过期时间', never: '永久',
      viewRaw: '原文', copyAll: '复制全部', wrap: '自动换行', newPaste: '新建',
      lines: '行', created: '创建于',
      burned: '这条内容设置了阅后即焚，现已从服务器删除，这是唯一一次查看。',
      notFound: '找不到这条内容。可能已过期、被删除，或者是阅后即焚内容且已被打开过。',
      deleteBtn: '删除', deleted: '已删除。', confirmDel: '确定现在删除吗？',
      previewTitle: '这个短链接指向哪里？',
      previewGo: '继续访问',
      previewNote: 'rapaste 不审核链接内容，请确认你信任这个地址再访问。',
      cli: '命令行用法',
      f1t: '随手分享代码', f1: '带行号的查看页面，另有纯文本地址，方便 curl 和脚本调用。',
      f2t: '可预览的短链接', f2: '在任意短链接后面加 +，点开前先看它跳到哪里。',
      f3t: '阅后即焚和有效期', f3: '贴的内容可以看一次就自动删除，所有内容都可以设置过期时间。',
      about: '关于', github: 'GitHub', tutorial: 'Rattle 中文教程',
      limitHit: '你的地址创建太频繁了，请一小时后再试。',
      errEmpty: '内容不能为空。', errUrl: '请输入以 http:// 或 https:// 开头的链接',
    },
  };
  const t = (k) => (T[lang][k] ?? T.en[k] ?? k);

  function apply(root) {
    (root || document).querySelectorAll('[data-t]').forEach((el) => { el.textContent = t(el.dataset.t); });
    (root || document).querySelectorAll('[data-tp]').forEach((el) => { el.placeholder = t(el.dataset.tp); });
  }

  let timer;
  function toast(msg) {
    let el = document.querySelector('.toast');
    if (!el) { el = document.createElement('div'); el.className = 'toast'; document.body.appendChild(el); }
    el.textContent = msg; el.classList.add('show');
    clearTimeout(timer); timer = setTimeout(() => el.classList.remove('show'), 1400);
  }
  async function copy(textValue) {
    try { await navigator.clipboard.writeText(textValue); }
    catch (_) {
      const ta = document.createElement('textarea'); ta.value = textValue; document.body.appendChild(ta);
      ta.select(); document.execCommand('copy'); ta.remove();
    }
    toast(t('copied'));
  }
  function fmtTime(sec) {
    if (!sec || sec === '0') return t('never');
    return new Date(Number(sec) * 1000).toLocaleString(lang === 'zh' ? 'zh-CN' : undefined);
  }
  function langSwitch() {
    const a = document.getElementById('hl');
    if (!a) return;
    a.textContent = lang === 'zh' ? 'English' : '中文';
    a.href = '?hl=' + (lang === 'zh' ? 'en' : 'zh');
  }

  window.RP = { lang, t, apply, toast, copy, fmtTime };
  document.addEventListener('DOMContentLoaded', () => { apply(); langSwitch(); });
})();
