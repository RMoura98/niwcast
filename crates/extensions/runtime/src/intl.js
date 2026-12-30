// QuickJS has no Intl. This covers what extensions use most, in English only: dates, numbers,
// relative times, plurals, lists and sorting. Other locales fall back to English. Named time zones
// come from the host, which knows the PC's zone rules; without it only UTC and the PC's own zone work.

import { hostCallSync } from "./host.js";

const g = globalThis;
const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
let machineZone = "UTC";
export function setMachineTimeZone(zone) {
  if (zone) machineZone = zone;
}

const pad = (value, size = 2) => String(value).padStart(size, "0");

function supported(locales) {
  return (Array.isArray(locales) ? locales : locales ? [locales] : []).map(String);
}

function base(name) {
  return class {
    static supportedLocalesOf(locales) {
      return supported(locales);
    }
    get [Symbol.toStringTag]() {
      return `Intl.${name}`;
    }
  };
}

function offsetMinutes(date, zone) {
  if (/^(utc|gmt|etc\/utc|etc\/gmt)$/i.test(zone)) return 0;
  const fixed = /^([+-])(\d\d):?(\d\d)$/.exec(zone);
  if (fixed) return (fixed[1] === "-" ? -1 : 1) * (Number(fixed[2]) * 60 + Number(fixed[3]));
  if (zone === machineZone) return -date.getTimezoneOffset();
  return hostCallSync("intl", "offset", [zone, date.getTime()]);
}

const DATE_FIELDS = ["weekday", "year", "month", "day"];
const TIME_FIELDS = ["hour", "minute", "second", "fractionalSecondDigits", "dayPeriod"];
const DATE_STYLES = {
  full: { weekday: "long", year: "numeric", month: "long", day: "numeric" },
  long: { year: "numeric", month: "long", day: "numeric" },
  medium: { year: "numeric", month: "short", day: "numeric" },
  short: { year: "2-digit", month: "numeric", day: "numeric" },
};
const TIME_STYLES = {
  full: { hour: "numeric", minute: "2-digit", second: "2-digit", timeZoneName: "long" },
  long: { hour: "numeric", minute: "2-digit", second: "2-digit", timeZoneName: "short" },
  medium: { hour: "numeric", minute: "2-digit", second: "2-digit" },
  short: { hour: "numeric", minute: "2-digit" },
};

class DateTimeFormat extends base("DateTimeFormat") {
  constructor(locales, options = {}, defaults = "date") {
    super();
    this._locale = supported(locales)[0] ?? "en-US";
    const o = { ...options };
    if (o.dateStyle) Object.assign(o, DATE_STYLES[o.dateStyle]);
    if (o.timeStyle) Object.assign(o, TIME_STYLES[o.timeStyle]);
    const wanted = [...DATE_FIELDS, ...TIME_FIELDS].some((field) => o[field] !== undefined);
    if (!wanted) {
      if (defaults !== "time") Object.assign(o, { year: "numeric", month: "numeric", day: "numeric" });
      if (defaults !== "date") Object.assign(o, { hour: "numeric", minute: "2-digit", second: "2-digit" });
    }
    this._options = o;
    this._zone = o.timeZone ?? machineZone;
    try {
      offsetMinutes(new Date(0), this._zone);
    } catch {
      throw new RangeError(`Invalid time zone specified: ${this._zone}`);
    }
    // en-GB and friends write the day first and use a 24-hour clock.
    this._dayFirst = !/^en(-US)?$/i.test(this._locale);
    this._h12 = o.hour12 ?? (o.hourCycle ? /^h1[12]$/.test(o.hourCycle) : !this._dayFirst);
    this.format = (date) => this.formatToParts(date).map((part) => part.value).join("");
  }
  formatToParts(input) {
    const date = input === undefined ? new Date() : new Date(input);
    if (Number.isNaN(date.getTime())) throw new RangeError("Invalid time value");
    const o = this._options;
    const offset = offsetMinutes(date, this._zone);
    const local = new Date(date.getTime() + offset * 60000);
    const parts = [];
    const add = (type, value) => parts.push({ type, value: String(value) });
    const literal = (value) => add("literal", value);

    const month = local.getUTCMonth();
    const values = {
      year: o.year && (o.year === "2-digit" ? pad(local.getUTCFullYear() % 100) : local.getUTCFullYear()),
      month: o.month && ({ long: MONTHS[month], short: MONTHS[month].slice(0, 3), narrow: MONTHS[month][0], "2-digit": pad(month + 1) }[o.month] ?? month + 1),
      day: o.day && (o.day === "2-digit" ? pad(local.getUTCDate()) : local.getUTCDate()),
    };
    if (o.weekday) {
      const day = DAYS[local.getUTCDay()];
      add("weekday", o.weekday === "long" ? day : o.weekday === "short" ? day.slice(0, 3) : day[0]);
    }
    const textual = ["long", "short", "narrow"].includes(o.month);
    const order = (this._dayFirst ? ["day", "month", "year"] : ["month", "day", "year"]).filter((field) => values[field] !== undefined);
    order.forEach((field, index) => {
      if (index === 0) {
        if (parts.length) literal(", ");
      } else if (!textual) literal("/");
      else literal(field === "year" && !this._dayFirst && values.day !== undefined ? ", " : " ");
      add(field, values[field]);
    });

    if (o.hour || o.minute || o.second) {
      if (parts.length) literal(o.dateStyle === "full" || o.dateStyle === "long" ? " at " : ", ");
      const hours = local.getUTCHours();
      const times = [];
      if (o.hour) {
        const shown = this._h12 ? hours % 12 || 12 : hours;
        times.push(["hour", o.hour === "2-digit" || !this._h12 ? pad(shown) : shown]);
      }
      if (o.minute) times.push(["minute", o.hour || o.second || o.minute === "2-digit" ? pad(local.getUTCMinutes()) : local.getUTCMinutes()]);
      if (o.second) times.push(["second", o.minute || o.second === "2-digit" ? pad(local.getUTCSeconds()) : local.getUTCSeconds()]);
      times.forEach(([type, value], index) => {
        if (index) literal(":");
        add(type, value);
      });
      if (o.fractionalSecondDigits) {
        literal(".");
        add("fractionalSecond", pad(local.getUTCMilliseconds(), 3).slice(0, o.fractionalSecondDigits));
      }
      if (o.hour && this._h12) {
        literal(" ");
        add("dayPeriod", hours < 12 ? "AM" : "PM");
      }
    }
    if (o.timeZoneName) {
      const size = Math.abs(offset);
      const text = `GMT${offset < 0 ? "-" : "+"}${Math.floor(size / 60)}${size % 60 ? `:${pad(size % 60)}` : ""}`;
      if (parts.length) literal(" ");
      add("timeZoneName", offset === 0 ? (/utc/i.test(this._zone) ? "UTC" : "GMT") : text);
    }
    return parts;
  }
  formatRange(start, end) {
    const [from, to] = [this.format(start), this.format(end)];
    return from === to ? from : `${from} – ${to}`;
  }
  resolvedOptions() {
    const { dateStyle, timeStyle, ...options } = this._options;
    return { locale: this._locale, calendar: "gregory", numberingSystem: "latn", ...options, timeZone: this._zone, hour12: this._h12 };
  }
}

const CURRENCIES = { USD: "$", EUR: "€", GBP: "£", JPY: "¥", INR: "₹", CNY: "CN¥", KRW: "₩", BRL: "R$", CAD: "CA$", AUD: "A$", MXN: "MX$", NZD: "NZ$", ILS: "₪", VND: "₫", HKD: "HK$", TWD: "NT$" };
const UNITS = { byte: "byte", kilobyte: "kB", megabyte: "MB", gigabyte: "GB", terabyte: "TB", celsius: "°C", fahrenheit: "°F", percent: "%", kilometer: "km", meter: "m", centimeter: "cm", mile: "mi", kilogram: "kg", gram: "g", pound: "lb", liter: "L", second: "sec", minute: "min", hour: "hr", day: "day", week: "wk", month: "mth", year: "yr", "kilometer-per-hour": "km/h", "mile-per-hour": "mph", "meter-per-second": "m/s" };

/// Rounds half away from zero on the decimal text, so 1.005 gives 1.01 as Intl does.
function rounded(value, digits) {
  const [mantissa, exponent = "0"] = String(value).split("e");
  const shifted = Math.round(Number(`${mantissa}e${Number(exponent) + digits}`));
  return Number(`${shifted}e-${digits}`).toFixed(digits);
}

class NumberFormat extends base("NumberFormat") {
  constructor(locales, options = {}) {
    super();
    this._locale = supported(locales)[0] ?? "en-US";
    this._options = { style: "decimal", notation: "standard", ...options };
    if (this._options.style === "currency" && !this._options.currency) throw new TypeError("Currency code is required with currency style.");
    this.format = (value) => this.formatToParts(value).map((part) => part.value).join("");
  }
  formatToParts(input) {
    const o = this._options;
    const big = typeof input === "bigint";
    let value = big ? input : Number(input);
    const negative = value < 0 || Object.is(value, -0);
    if (negative) value = -value;
    const parts = [];
    const add = (type, text) => parts.push({ type, value: text });

    let suffix = "";
    if (!big && o.style === "percent") value *= 100;
    const compact = !big && o.notation === "compact";
    if (compact) {
      const step = value >= 999.5e9 ? 4 : value >= 999.5e6 ? 3 : value >= 999.5e3 ? 2 : value >= 1000 ? 1 : 0;
      value /= 1000 ** step;
      suffix = o.compactDisplay === "long" ? ["", " thousand", " million", " billion", " trillion"][step] : ["", "K", "M", "B", "T"][step];
    }

    let text;
    if (big) text = String(value);
    else if (Number.isNaN(value)) text = "NaN";
    else if (!Number.isFinite(value)) text = "∞";
    else if (o.maximumSignificantDigits !== undefined || (compact && o.maximumFractionDigits === undefined && o.minimumFractionDigits === undefined)) {
      const digits = o.maximumSignificantDigits ?? 2;
      const integer = Math.floor(value) === 0 ? 1 : String(Math.floor(value)).length;
      const precision = compact && o.maximumSignificantDigits === undefined ? Math.max(digits, integer) : digits;
      text = value === 0 ? "0" : rounded(value, Math.max(0, precision - Math.floor(Math.log10(value)) - 1));
      if (precision < integer) text = String(Number(value.toPrecision(precision)));
      if (text.includes(".")) text = text.replace(/\.?0+$/, "");
    } else {
      const zeroDecimal = /^(JPY|KRW|VND|CLP)$/i.test(o.currency ?? "");
      const usual = o.style === "currency" ? (zeroDecimal ? 0 : 2) : 0;
      const minimum = o.minimumFractionDigits ?? Math.min(usual, o.maximumFractionDigits ?? usual);
      const maximum = o.maximumFractionDigits ?? Math.max(minimum, o.style === "currency" ? usual : o.style === "percent" ? 0 : 3);
      if (minimum > maximum) throw new RangeError("maximumFractionDigits value is out of range.");
      text = value >= 1e21 ? BigInt(value).toString() : rounded(value, maximum);
      if (maximum > minimum && text.includes(".")) {
        let end = text.length;
        while (end > text.indexOf(".") + 1 + minimum && text[end - 1] === "0") end--;
        text = text.slice(0, end).replace(/\.$/, "");
      }
    }

    const display = o.signDisplay ?? "auto";
    if (negative && display !== "never" && !(display === "exceptZero" && Number(text) === 0)) add("minusSign", "-");
    else if (!negative && (display === "always" || (display === "exceptZero" && Number(text) !== 0))) add("plusSign", "+");

    const code = String(o.currency ?? "").toUpperCase();
    if (o.style === "currency" && o.currencyDisplay !== "name") {
      const symbol = o.currencyDisplay === "code" ? code : (CURRENCIES[code] ?? code);
      add("currency", o.currencyDisplay === "narrowSymbol" ? symbol.replace(/^[A-Z]+(?=\W)/, "") : symbol);
      if (/^[A-Z]+$/.test(symbol)) add("literal", "\u00a0");
    }
    const [integer, fraction] = text.split(".");
    const whole = integer.padStart(o.minimumIntegerDigits ?? 1, "0");
    const grouping = o.useGrouping !== false && o.useGrouping !== "false" && /^\d+$/.test(whole);
    (grouping ? whole.replace(/\B(?=(\d{3})+$)/g, ",") : whole).split(",").forEach((group, index) => {
      if (index) add("group", ",");
      add("integer", group);
    });
    if (fraction) {
      add("decimal", ".");
      add("fraction", fraction);
    }
    if (suffix) add("compact", suffix);
    if (o.style === "percent") add("percentSign", "%");
    if (o.style === "currency" && o.currencyDisplay === "name") add("literal", ` ${code}`);
    if (o.style === "unit") {
      const plural = Number(text) === 1 ? "" : "s";
      const unit = o.unitDisplay === "long" ? ` ${o.unit}${plural}` : UNITS[o.unit] ?? o.unit;
      add("unit", /^[°%]/.test(unit) || unit.startsWith(" ") ? unit : ` ${unit}`);
    }
    return parts;
  }
  formatRange(start, end) {
    return `${this.format(start)}–${this.format(end)}`;
  }
  resolvedOptions() {
    return { locale: this._locale, numberingSystem: "latn", ...this._options };
  }
}

class PluralRules extends base("PluralRules") {
  constructor(locales, options = {}) {
    super();
    this._locale = supported(locales)[0] ?? "en-US";
    this._type = options?.type ?? "cardinal";
  }
  select(value) {
    if (this._type === "cardinal") return value === 1 ? "one" : "other";
    const [ten, hundred] = [value % 10, value % 100];
    if (ten === 1 && hundred !== 11) return "one";
    if (ten === 2 && hundred !== 12) return "two";
    if (ten === 3 && hundred !== 13) return "few";
    return "other";
  }
  resolvedOptions() {
    return { locale: this._locale, type: this._type };
  }
}

const NEAR = {
  day: { "-1": "yesterday", 0: "today", 1: "tomorrow" },
  year: { "-1": "last year", 0: "this year", 1: "next year" },
  quarter: { "-1": "last quarter", 0: "this quarter", 1: "next quarter" },
  month: { "-1": "last month", 0: "this month", 1: "next month" },
  week: { "-1": "last week", 0: "this week", 1: "next week" },
  hour: { 0: "this hour" },
  minute: { 0: "this minute" },
  second: { 0: "now" },
};
const SHORT_UNITS = { second: "sec.", minute: "min.", hour: "hr.", day: "day", week: "wk.", month: "mo.", quarter: "qtr.", year: "yr." };

class RelativeTimeFormat extends base("RelativeTimeFormat") {
  constructor(locales, options = {}) {
    super();
    this._locale = supported(locales)[0] ?? "en-US";
    this._options = { numeric: "always", style: "long", ...options };
  }
  format(value, unit) {
    const name = String(unit).replace(/s$/, "");
    if (!(name in NEAR)) throw new RangeError(`Invalid unit argument for format() '${unit}'`);
    const near = NEAR[name][value];
    if (this._options.numeric === "auto" && near) return near;
    const size = Math.abs(value);
    const short = this._options.style !== "long" && name !== "day";
    const label = short ? SHORT_UNITS[name] : `${name}${size === 1 ? "" : "s"}`;
    const text = `${new NumberFormat().format(size)} ${label}`;
    return value < 0 || Object.is(value, -0) ? `${text} ago` : `in ${text}`;
  }
  formatToParts(value, unit) {
    return [{ type: "literal", value: this.format(value, unit) }];
  }
  resolvedOptions() {
    return { locale: this._locale, numberingSystem: "latn", ...this._options };
  }
}

class ListFormat extends base("ListFormat") {
  constructor(locales, options = {}) {
    super();
    this._options = { type: "conjunction", style: "long", ...options };
  }
  format(list) {
    const items = [...list].map(String);
    const word = { conjunction: "and", disjunction: "or" }[this._options.type];
    if (items.length < 2) return items.join("");
    if (!word) return items.join(", ");
    if (items.length === 2) return items.join(` ${word} `);
    return `${items.slice(0, -1).join(", ")}, ${word} ${items.at(-1)}`;
  }
}

function sortKey(text, sensitivity) {
  const plain = String(text).normalize("NFD");
  if (sensitivity === "base" || sensitivity === "case") return plain.replace(/\p{M}/gu, "");
  return plain;
}

function compare(a, b, options = {}) {
  const sensitivity = options.sensitivity ?? "variant";
  let [left, right] = [sortKey(a, "base").toLowerCase(), sortKey(b, "base").toLowerCase()];
  if (options.ignorePunctuation) [left, right] = [left, right].map((text) => text.replace(/[\p{P}\s]/gu, ""));
  if (options.numeric) {
    const [x, y] = [left, right].map((text) => text.match(/\d+|\D+/g) ?? []);
    for (let i = 0; i < Math.min(x.length, y.length); i++) {
      if (x[i] === y[i]) continue;
      const bothNumbers = /^\d/.test(x[i]) && /^\d/.test(y[i]);
      if (bothNumbers && Number(x[i]) !== Number(y[i])) return Number(x[i]) < Number(y[i]) ? -1 : 1;
      if (!bothNumbers) return rank(x[i], y[i]);
    }
    if (x.length !== y.length) return x.length < y.length ? -1 : 1;
  }
  const order = rank(left, right);
  if (order || sensitivity === "base") return order;
  if (sensitivity !== "case") {
    const [x, y] = [sortKey(a).toLowerCase(), sortKey(b).toLowerCase()];
    if (x !== y) return x < y ? -1 : 1;
  }
  if (sensitivity === "accent" || a === b) return 0;
  // Lower case sorts before upper case, as ICU does.
  return String(a) > String(b) ? -1 : 1;
}

/// Punctuation, then digits, then letters: comparing code units alone would put "_" after "Z".
function rank(a, b) {
  if (a === b) return 0;
  const [x, y] = [[...a], [...b]];
  const kind = (char) => (/\p{L}/u.test(char) ? 2 : /\p{N}/u.test(char) ? 1 : 0);
  for (let i = 0; i < Math.min(x.length, y.length); i++) {
    if (x[i] === y[i]) continue;
    const [p, q] = [kind(x[i]), kind(y[i])];
    if (p !== q) return p < q ? -1 : 1;
    return x[i] < y[i] ? -1 : 1;
  }
  return x.length < y.length ? -1 : 1;
}

class Collator extends base("Collator") {
  constructor(locales, options = {}) {
    super();
    this._locale = supported(locales)[0] ?? "en-US";
    this._options = { usage: "sort", sensitivity: "variant", ...options };
    this.compare = (a, b) => compare(String(a), String(b), this._options);
  }
  resolvedOptions() {
    return { locale: this._locale, ...this._options };
  }
}

/// Splits into user-visible characters: base letter with its marks, joined emoji, flags.
const GRAPHEME = /\r\n|\p{RI}\p{RI}|\p{Emoji}(?:\p{EMod}|\uFE0F\u20E3?|[\u{E0020}-\u{E007E}]+\u{E007F})?(?:\u200D\p{Emoji}(?:\p{EMod}|\uFE0F)?)*|\P{M}[\p{M}\u200D]*|\p{M}+/gsu;

class Segmenter extends base("Segmenter") {
  constructor(locales, options = {}) {
    super();
    this._granularity = options?.granularity ?? "grapheme";
  }
  segment(input) {
    const text = String(input);
    const pattern = { grapheme: GRAPHEME, word: /[\p{L}\p{N}_'’]+|[^\p{L}\p{N}_'’]/gu, sentence: /[^.!?]+[.!?]*\s*/gu }[this._granularity];
    const words = this._granularity === "word";
    return {
      *[Symbol.iterator]() {
        for (const match of text.matchAll(pattern)) {
          const entry = { segment: match[0], index: match.index, input: text };
          if (words) entry.isWordLike = /[\p{L}\p{N}]/u.test(match[0]);
          yield entry;
        }
      },
    };
  }
}

const REGIONS = { US: "United States", GB: "United Kingdom", PT: "Portugal", ES: "Spain", FR: "France", DE: "Germany", IT: "Italy", BR: "Brazil", JP: "Japan", CN: "China", IN: "India", CA: "Canada", AU: "Australia" };

class DisplayNames extends base("DisplayNames") {
  constructor(locales, options = {}) {
    super();
    this._type = options.type;
  }
  of(code) {
    return this._type === "region" ? (REGIONS[code] ?? code) : code;
  }
}

if (!g.Intl) {
  // Intl's constructors also work without `new`.
  const callable = (Type) => new Proxy(Type, { apply: (target, self, args) => new target(...args) });
  g.Intl = {
    DateTimeFormat: callable(DateTimeFormat),
    NumberFormat: callable(NumberFormat),
    Collator: callable(Collator),
    PluralRules, RelativeTimeFormat, ListFormat, Segmenter, DisplayNames,
    getCanonicalLocales: supported,
    supportedValuesOf: () => [],
  };
  const define = (target, name, value) => Object.defineProperty(target, name, { value, writable: true, configurable: true });
  const dateMethod = (defaults) => function (locales, options) {
    return Number.isNaN(this.getTime()) ? "Invalid Date" : new DateTimeFormat(locales, options, defaults).format(this);
  };
  define(Date.prototype, "toLocaleString", dateMethod("all"));
  define(Date.prototype, "toLocaleDateString", dateMethod("date"));
  define(Date.prototype, "toLocaleTimeString", dateMethod("time"));
  const numberMethod = function (locales, options) {
    return new NumberFormat(locales, options).format(this.valueOf());
  };
  define(Number.prototype, "toLocaleString", numberMethod);
  define(BigInt.prototype, "toLocaleString", numberMethod);
  define(String.prototype, "localeCompare", function (other, locales, options) {
    return compare(String(this), String(other), options ?? {});
  });
}
