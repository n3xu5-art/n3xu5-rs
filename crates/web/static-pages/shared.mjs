// The same steps as `size` in crates/core/src/words.rs, whose tests also run on this copy.
export const size = (n) => {
  const b = Math.max(0, n);
  if (b < 1024) return b + ' bytes';
  if (b < 1023.5 * 1024) return Math.round(b / 1024) + ' KB';
  if (b < 1023.95 * 1024 ** 2) return (b / 1024 ** 2).toFixed(1) + ' MB';
  if (b < 1023.95 * 1024 ** 3) return (b / 1024 ** 3).toFixed(1) + ' GB';
  return (b / 1024 ** 4).toFixed(2) + ' TB';
};

// The web addresses in plain text: [words, address, words, …]. What is opened is what is read. The
// desktop app cuts them the same way (`links_in`): "(see https://x.example/a)" has no ")" in it.
export function splitLinks(text) {
  const out = [''];
  for (const part of String(text).split(/(https?:\/\/[^\s<>"]+)/)) {
    let url = /^https?:\/\//.test(part) ? part.replace(/[.,;:!?'*\]]+$/, '') : '';
    const count = (c) => url.split(c).length - 1;
    while (url.endsWith(')') && count(')') > count('(')) url = url.slice(0, -1);
    if (/^https?:\/\/./.test(url)) out.push(url, part.slice(url.length));
    else out[out.length - 1] += part;
  }
  return out;
}
