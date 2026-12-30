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

// In a list, as in the desktop app: the time for today, else the day, with the year if it's another.
// A format that the member picked shows every day in full.
function short(date) {
  const parts = (t, fields) => new Intl.DateTimeFormat('en', { timeZone, ...fields }).format(t);
  const day = { year: 'numeric', month: 'numeric', day: 'numeric' };
  if (parts(date, day) === parts(new Date(), day)) {
    return new Intl.DateTimeFormat(locale, { timeZone, numberingSystem, hour: 'numeric', minute: '2-digit', hour12 }).format(date);
  }
  const thisYear = parts(date, { year: 'numeric' }) === parts(new Date(), { year: 'numeric' });
  if (dateFormat !== 'auto' || calendar !== 'gregory' || !thisYear) return formatter(false).format(date);
  return new Intl.DateTimeFormat(locale, { timeZone, numberingSystem, month: 'short', day: 'numeric' }).format(date);
}

// Every printed time: replace the server's UTC text with the member's skin.
export function showTimes(root) {
  for (const el of root.querySelectorAll('time[data-unix]')) {
    const unix = Number(el.dataset.unix);
    if (!Number.isFinite(unix)) continue;
    try {
      const date = new Date(unix * 1000);
      const full = dateFormat === 'unix' ? String(unix) : formatter(true).format(date);
      const inList = el.hasAttribute('data-short') && dateFormat !== 'unix';
      el.textContent = inList ? short(date) : full;
      if (inList) el.title = full;
    } catch {
      // An unknown zone or calendar: keep the server's text.
    }
  }
}
showTimes(document);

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

// What's typed into a date-and-time field means the member's zone, as what's shown does. The
// server takes a time with no offset as UTC, so the form sends it in UTC. Without this script
// both typing and reading are in UTC, which still agree.
function utcFrom(wall, zone) {
  const asUtc = Date.parse(`${wall}Z`);
  if (!zone) return new Date(wall).toISOString();
  const parts = new Intl.DateTimeFormat('en-US', {
    timeZone: zone, hourCycle: 'h23', year: 'numeric', month: 'numeric', day: 'numeric',
    hour: 'numeric', minute: 'numeric', second: 'numeric',
  });
  const offsetAt = (t) => {
    const p = Object.fromEntries(parts.formatToParts(t).map((x) => [x.type, Number(x.value)]));
    return Date.UTC(p.year, p.month - 1, p.day, p.hour, p.minute, p.second) - t;
  };
  // Twice, because the offset at the guess may be the other side of a clock change.
  let t = asUtc - offsetAt(asUtc);
  t = asUtc - offsetAt(t);
  return new Date(t).toISOString();
}

// The calendar puts an event on its day in the member's zone. Without the setting, only the browser
// knows the zone: say it one time, and take it along to the next page.
if (!prefs.time_zone && document.querySelector('[data-ask-zone]')) {
  const zone = new Intl.DateTimeFormat().resolvedOptions().timeZone;
  const here = new URL(location.href);
  if (zone && zone !== 'UTC' && here.searchParams.get('tz') !== zone) {
    here.searchParams.set('tz', zone);
    location.replace(here.href);
  }
  for (const a of document.querySelectorAll('a[href^="/cal/?"]')) {
    const to = new URL(a.href);
    to.searchParams.set('tz', zone);
    a.href = to.href;
  }
}

// A field that has a time already: the server wrote it in UTC, and a member reads their own zone.
for (const field of document.querySelectorAll('input[type="datetime-local"][data-unix]')) {
  try {
    const wall = new Intl.DateTimeFormat('sv-SE', {
      timeZone, year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit',
    }).format(new Date(Number(field.dataset.unix) * 1000));
    field.value = field.defaultValue = wall.replace(' ', 'T');
  } catch {
    // An unknown zone: the form then sends what is there, which is UTC.
  }
}

for (const form of document.querySelectorAll('form')) {
  const fields = form.querySelectorAll('input[type="datetime-local"]');
  if (!fields.length) continue;
  form.addEventListener('formdata', (e) => {
    for (const field of fields) {
      if (!field.value) continue;
      try {
        e.formData.set(field.name, utcFrom(field.value, timeZone));
      } catch {
        // An unknown zone: send what was typed, which the server reads as UTC.
      }
    }
  });
}

// Fill the time-zone list, when the settings form is on the page, grouped by region. Without
// this script it offers the browser default and the saved zone, and nothing here uses the choice.
const zones = document.getElementById('tz-list');
if (zones && typeof Intl.supportedValuesOf === 'function') {
  try {
    const current = zones.value;
    const here = new Intl.DateTimeFormat().resolvedOptions().timeZone;
    if (here) zones.options[0].textContent = `browser default (${here})`;
    if (current) zones.options[1].remove();
    // The browser's list leaves UTC out.
    const utc = document.createElement('option');
    utc.textContent = 'UTC';
    zones.append(utc);
    const regions = new Map();
    for (const zone of Intl.supportedValuesOf('timeZone')) {
      const region = zone.includes('/') ? zone.split('/')[0] : 'Other';
      if (!regions.has(region)) {
        const group = document.createElement('optgroup');
        group.label = region;
        regions.set(region, group);
        zones.append(group);
      }
      const option = document.createElement('option');
      option.textContent = zone.replaceAll('_', ' ');
      option.value = zone;
      regions.get(region).append(option);
    }
    zones.value = current;
    // A saved zone this browser doesn't list keeps its place rather than being lost on save.
    if (zones.value !== current) {
      const kept = document.createElement('option');
      kept.textContent = current;
      kept.value = current;
      zones.append(kept);
      zones.value = current;
    }
  } catch {
    // Older browsers simply offer what the server printed.
  }
}
