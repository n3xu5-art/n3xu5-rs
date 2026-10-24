export function renderMarkdown(src) {
  const esc = s => String(s).replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
  const inline = t => {
    const codes = [];
    let s = esc(t).replace(/`([^`\n]+)`/g, (_, c) => { codes.push(c); return '\u0000' + (codes.length - 1) + '\u0000'; });
    s = s.replace(/\[([^\]\n]+)\]\((https?:\/\/[^\s)"<>]+|mailto:[^\s)"<>]+)\)/g, '<a href="$2" rel="noopener noreferrer">$1</a>');
    s = s.replace(/\*\*([^*\n]+)\*\*/g, '<strong>$1</strong>')
         .replace(/(^|[^*])\*([^*\n]+)\*(?!\*)/g, '$1<em>$2</em>')
         .replace(/(^|[^\w])_([^_\n]+)_(?!\w)/g, '$1<em>$2</em>');
    s = s.split(/(<a [^>]*>[\s\S]*?<\/a>)/).map((seg, i) => i % 2 ? seg :
      seg.replace(/(^|[\s(>])(https?:\/\/[^\s<]+)/g, (m, pre, u) => {
        const x = u.replace(/(?:[.,;:!?)]|&quot;|&#39;)+$/, '');
        return pre + '<a href="' + x + '" rel="noopener noreferrer">' + x + '</a>' + u.slice(x.length);
      })).join('');
    return s.replace(/\u0000(\d+)\u0000/g, (_, n) => '<code>' + codes[+n] + '</code>');
  };
  const LIST = /^\s*([-*]|\d+\.)\s+/, HR = /^(-{3,}|\*{3,}|_{3,})\s*$/;
  const lines = String(src).replace(/\r\n?/g, '\n').split('\n');
  const out = [];
  let i = 0;
  while (i < lines.length) {
    const ln = lines[i];
    let m;
    if (/^```/.test(ln)) {
      const buf = [];
      i++;
      while (i < lines.length && !/^```/.test(lines[i])) buf.push(lines[i++]);
      i++;
      out.push('<pre>' + esc(buf.join('\n')) + '</pre>');
    } else if (!ln.trim()) {
      i++;
    } else if ((m = ln.match(/^(#{1,3})\s+(.+)$/))) {
      out.push('<h' + m[1].length + '>' + inline(m[2]) + '</h' + m[1].length + '>');
      i++;
    } else if (HR.test(ln)) {
      out.push('<hr>');
      i++;
    } else if (/^>\s?/.test(ln)) {
      const buf = [];
      while (i < lines.length && /^>\s?/.test(lines[i])) buf.push(lines[i++].replace(/^>\s?/, ''));
      out.push('<blockquote>' + renderMarkdown(buf.join('\n')) + '</blockquote>');
    } else if (LIST.test(ln)) {
      const tag = /^\s*\d+\./.test(ln) ? 'ol' : 'ul', items = [];
      while (i < lines.length && LIST.test(lines[i])) items.push(lines[i++].replace(LIST, ''));
      out.push('<' + tag + '>' + items.map(x => '<li>' + inline(x) + '</li>').join('') + '</' + tag + '>');
    } else {
      const buf = [ln];
      i++;
      while (i < lines.length && lines[i].trim() && !/^(```|#{1,3}\s|>\s?)/.test(lines[i]) && !LIST.test(lines[i]) && !HR.test(lines[i])) buf.push(lines[i++]);
      out.push('<p>' + buf.map(inline).join('<br>') + '</p>');
    }
  }
  return out.join('\n');
}
