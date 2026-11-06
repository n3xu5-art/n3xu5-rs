// Date formatting for signed-in pages (RS-91).
//
// The server prints every time in UTC Gregorian and marks it with
// <time data-unix="SECONDS">…</time>, so the site works with no JavaScript. This module
// restyles those elements with Intl.DateTimeFormat, which knows every IANA zone and calendar.
// If the browser doesn't know a chosen zone or calendar, the server's text is left alone.

const meta = document.querySelector('meta[name="n3xu5-dates"]');
let prefs = {};
try {
  prefs = JSON.parse(meta?.content || '{}');
} catch {
  // Keep the defaults.
}

const dateFormat = prefs.date_format || 'auto';
const timeZone = prefs.time_zone || undefined;
const calendar = prefs.calendar_system || 'gregory';
const numberingSystem = prefs.numerals || 'latn';
const hour12 = prefs.clock_24h === false;

// The locale only decides the order of numeric fields; the calendar and numbering system
// come from the member's settings.
const locale =
  dateFormat === 'dmy' || dateFormat === 'long'
    ? 'en-GB'
    : dateFormat === 'mdy'
      ? 'en-US'
      : dateFormat === 'iso'
        ? 'sv-SE'
        : undefined;

function dateFields() {
  switch (dateFormat) {
    case 'iso':
      return { year: 'numeric', month: '2-digit', day: '2-digit' };
    case 'dmy':
      return { day: 'numeric', month: 'numeric', year: 'numeric' };
    case 'mdy':
      return { month: 'numeric', day: 'numeric', year: 'numeric' };
    case 'long':
      return { day: 'numeric', month: 'long', year: 'numeric' };
    default:
      return { year: 'numeric', month: 'numeric', day: 'numeric' };
  }
}

function formatter(withTime) {
  const options = { calendar, numberingSystem, timeZone, ...dateFields() };
  if (withTime) Object.assign(options, { hour: 'numeric', minute: '2-digit', hour12 });
  return new Intl.DateTimeFormat(locale, options);
}

// Every printed time: replace the server's UTC text with the member's skin.
for (const el of document.querySelectorAll('time[data-unix]')) {
  const unix = Number(el.dataset.unix);
  if (!Number.isFinite(unix)) continue;
  try {
    el.textContent =
      dateFormat === 'unix'
        ? String(unix)
        : formatter(true).format(new Date(unix * 1000));
  } catch {
    // An unknown zone or calendar: keep the server's text.
  }
}

// Month-grid days: add the chosen calendar's day number beside the Gregorian one.
if (calendar !== 'gregory' || numberingSystem !== 'latn') {
  for (const el of document.querySelectorAll('.dn[data-unix]')) {
    const unix = Number(el.dataset.unix);
    if (!Number.isFinite(unix)) continue;
    try {
      const text = new Intl.DateTimeFormat(locale, {
        calendar,
        numberingSystem,
        timeZone,
        day: 'numeric',
      }).format(new Date(unix * 1000));
      const hint = document.createElement('span');
      hint.className = 'hint';
      hint.textContent = ` ${text}`;
      el.append(hint);
    } catch {
      // Keep the Gregorian day.
    }
  }
}

// Fill the time-zone suggestions, when the settings form is on the page.
const zones = document.getElementById('tz-list');
if (zones && typeof Intl.supportedValuesOf === 'function') {
  try {
    for (const zone of Intl.supportedValuesOf('timeZone')) {
      const option = document.createElement('option');
      option.value = zone;
      zones.append(option);
    }
  } catch {
    // Older browsers simply offer the current value.
  }
}
