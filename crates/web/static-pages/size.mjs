// The same steps as `size` in crates/core/src/words.rs, whose tests also run on this copy.
export const size = (n) => {
  const b = Math.max(0, n);
  if (b < 1024) return b + ' bytes';
  if (b < 1023.5 * 1024) return Math.round(b / 1024) + ' KB';
  if (b < 1023.95 * 1024 ** 2) return (b / 1024 ** 2).toFixed(1) + ' MB';
  if (b < 1023.95 * 1024 ** 3) return (b / 1024 ** 3).toFixed(1) + ' GB';
  return (b / 1024 ** 4).toFixed(2) + ' TB';
};
