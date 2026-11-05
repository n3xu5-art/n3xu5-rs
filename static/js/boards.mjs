import { whenUnlocked } from '/unlock.mjs';
import { keyInfo } from '/udk.mjs';
import {
  listGroups, groupDetail, lookUp, createGroup, addMember, removeMember, leaveGroup, deleteGroup,
  openKeys, sealText, openText, groupApi,
} from '/groups.mjs';
// Private boards (docs/design/GROUPS.md): encrypted in the browser under a group key. The server
// stores names and posts as ciphertext. Everything
// here is rendered with textContent: what members write is never treated as HTML.
const root = document.getElementById('spaces');
const b64url = u8 => { let s = ''; for (const b of u8) s += String.fromCharCode(b); return btoa(s).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, ''); };
const el = (tag, props = {}, ...kids) => { const e = Object.assign(document.createElement(tag), props); e.append(...kids); return e; };
const button = (text, onClick) => { const b = el('button', { type: 'button', textContent: text }); b.addEventListener('click', onClick); return b; };
const when = t => new Date(t * 1000).toISOString().slice(0, 16).replace('T', ' ');
const say = (box, text, cls = 'hint') => { box.textContent = text; box.className = cls; };
const guarded = (status, fn) => async (...a) => { try { await fn(...a); } catch (e) { say(status, e.message, 'err'); } };

async function nameOf(group, ring) {
  try { return await openText(ring, group.name_version, group.name_ct); } catch { return '(unreadable)'; }
}

// ── the list ──────────────────────────────────────────────────────────────────────────────
async function showList(dataKey) {
  root.textContent = '';
  const status = el('span', { className: 'hint', role: 'status' });
  const name = el('input', { id: 'space-name', placeholder: 'a name only members can read' });
  const create = button('create', guarded(status, async () => {
    if (!name.value.trim()) return say(status, 'give it a name', 'err');
    create.disabled = true;
    say(status, 'creating...');
    const me = await keyInfo();
    const id = await createGroup('board', name.value.trim(), me.data_pubkey);
    location.href = '/boards/' + id;
  }));
  root.append(el('div', { className: 'panel' },
    el('label', { htmlFor: 'space-name', textContent: 'new board' }), name, ' ', create, ' ', status));
  const groups = await listGroups('board');
  if (!groups.length) {
    root.append(el('p', { className: 'hint', textContent: 'No boards yet. Create one, then add people by their handle.' }));
    return;
  }
  const list = el('ul');
  for (const g of groups) {
    const ring = await openKeys(g, dataKey);
    list.append(el('li', {}, el('a', { href: '/boards/' + g.id, textContent: await nameOf(g, ring) }),
      g.role === 'owner' ? el('span', { className: 'hint', textContent: ' · yours' }) : ''));
  }
  root.append(list);
}

// ── members ───────────────────────────────────────────────────────────────────────────────
async function showMembers(box, group, detail, ring, me, reload) {
  const status = el('span', { className: 'hint', role: 'status' });
  const owner = detail.owner_id === me.user_id;
  const list = el('ul');
  for (const m of detail.members) {
    const row = el('li', {}, m.handle + (m.role === 'owner' ? ' (owner)' : ''));
    if (owner && m.user_id !== me.user_id) {
      row.append(' ', button('remove', guarded(status, async () => {
        if (!confirm('Remove ' + m.handle + '? They keep anything they already saved, but can\'t read what comes next.')) return;
        say(status, 'removing and changing the key...');
        await removeMember(group, detail, m.user_id);
        await reload();
      })));
    }
    list.append(row);
  }
  const panel = el('div', { className: 'panel' }, el('h2', { textContent: 'members' }), list);
  if (owner) {
    const handle = el('input', { id: 'space-add', placeholder: 'their handle', autocomplete: 'off' });
    panel.append(el('label', { htmlFor: 'space-add', textContent: 'add someone' }), handle, ' ',
      button('add', guarded(status, async () => {
        const member = await lookUp(handle.value.trim()).catch(() => { throw new Error('no member with keys has that handle (they need to have opened mail or files once)'); });
        if (!confirm('Add ' + member.handle + '?\n\nTheir key fingerprint:\n' + member.fingerprint + '\n\nFor the strongest protection, compare this with them directly.')) return;
        say(status, 'adding...');
        await addMember(group, ring, member);
        await reload();
      })));
    panel.append(' ', button('delete this board', guarded(status, async () => {
      if (!confirm('Delete this board and everything in it, for everyone? This can\'t be undone.')) return;
      await deleteGroup(group.id);
      location.href = '/boards';
    })));
  } else {
    panel.append(button('leave', guarded(status, async () => {
      if (!confirm('Leave this board?')) return;
      await leaveGroup(group.id);
      location.href = '/boards';
    })));
  }
  panel.append(' ', status);
  box.append(panel);
}

// ── a private board ───────────────────────────────────────────────────────────────────────
async function readPost(ring, p) {
  try { return JSON.parse(await openText(ring, p.key_version, p.body_ct)); } catch { return { t: '(unreadable)', b: '' }; }
}
async function showBoard(box, group, ring, me) {
  const topic = Number(new URLSearchParams(location.search).get('topic')) || 0;
  const status = el('span', { className: 'hint', role: 'status' });
  const body = el('textarea', { id: 'post-body', rows: 4 });
  const post = async (extra, payload) => {
    const body_ct = await sealText(ring, group, JSON.stringify(payload));
    await groupApi('/api/groups/' + group.id + '/posts', { body_ct, key_version: group.key_version, ...extra });
    location.reload();
  };
  const del = p => button('delete', guarded(status, async () => {
    if (!confirm('Delete this?')) return;
    await groupApi('/api/groups/' + group.id + '/posts/' + p.id + '/delete', {});
    location.reload();
  }));
  const mine = p => p.author_id === me.user_id || group.role === 'owner';
  if (topic) {
    const { posts } = await groupApi('/api/groups/' + group.id + '/posts?topic=' + topic);
    box.append(el('p', {}, el('a', { href: location.pathname, textContent: '← all topics' })));
    for (const p of posts) {
      const c = await readPost(ring, p);
      const art = el('article', { className: 'panel' });
      if (c.t) art.append(el('h2', { textContent: c.t }));
      art.append(el('p', { className: 'hint', textContent: (p.author_handle || 'gone') + ' · ' + when(p.created_at) + ' ' }));
      if (mine(p)) art.lastChild.append(del(p));
      art.append(el('p', { textContent: c.b, style: 'white-space:pre-wrap' }));
      box.append(art);
    }
    box.append(el('div', { className: 'panel' }, el('label', { htmlFor: 'post-body', textContent: 'reply' }), body,
      button('post', guarded(status, async () => {
        if (!body.value.trim()) return say(status, 'write something first', 'err');
        await post({ parent_id: topic }, { b: body.value });
      })), ' ', status));
    return;
  }
  const title = el('input', { id: 'post-title' });
  box.append(el('div', { className: 'panel' }, el('label', { htmlFor: 'post-title', textContent: 'new topic' }), title,
    el('label', { htmlFor: 'post-body', textContent: 'message' }), body,
    button('post', guarded(status, async () => {
      if (!title.value.trim()) return say(status, 'give it a title', 'err');
      await post({}, { t: title.value.trim(), b: body.value });
    })), ' ', status));
  const { posts } = await groupApi('/api/groups/' + group.id + '/posts');
  const list = el('ul');
  for (const p of posts) {
    const c = await readPost(ring, p);
    list.append(el('li', {}, el('a', { href: '?topic=' + p.id, textContent: c.t || '(untitled)' }), ' ',
      el('span', { className: 'hint', textContent: (p.author_handle || 'gone') + ' · ' + (p.reply_count || 0) + ' replies · ' + when(p.created_at) })));
  }
  box.append(posts.length ? list : el('p', { className: 'hint', textContent: 'No topics yet.' }));
}

// ── shared documents ──────────────────────────────────────────────────────────────────────
// ── one board ─────────────────────────────────────────────────────────────────────────────
async function showSpace(id, dataKey, me) {
  const reload = () => showSpace(id, dataKey, me);
  const group = (await listGroups()).find(g => g.id === id);
  root.textContent = '';
  if (!group) { root.append(el('p', { textContent: 'That board doesn\'t exist, or you\'re not in it.' })); return; }
  const ring = await openKeys(group, dataKey);
  const detail = await groupDetail(id);
  const self = detail.members.find(m => m.handle === me.handle);
  const who = { user_id: self.user_id };
  root.append(el('h2', { textContent: await nameOf(group, ring) }));
  await showBoard(root, group, ring, who);
  await showMembers(root, group, detail, ring, who, reload);
}

const dataKey = await whenUnlocked();
const me = await (await fetch('/auth/session')).json();
const id = Number(root.dataset.space) || 0;
await (id ? showSpace(id, dataKey, me) : showList(dataKey)).catch(e => { root.append(el('p', { className: 'err', textContent: e.message })); });
