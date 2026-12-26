static int ae_hex_val(char c) {
  if (c >= '0' && c <= '9') return c - '0';
  if (c >= 'a' && c <= 'f') return c - 'a' + 10;
  if (c >= 'A' && c <= 'F') return c - 'A' + 10;
  return -1;
}
/* White space for JavaScript: its bytes at `s`, or 0. */
static size_t ae_space(const char *s) {
  if (*s == ' ' || (*s >= 9 && *s <= 13)) return 1;
  if ((unsigned char)*s < 0xC2) return 0;
  size_t len;
  uint32_t c = ae_utf8((const unsigned char*)s, &len);
  return c == 0xA0 || c == 0x1680 || (c >= 0x2000 && c <= 0x200A) || c == 0x2028 || c == 0x2029
    || c == 0x202F || c == 0x205F || c == 0x3000 || c == 0xFEFF ? len : 0;
}
static const char *ae_str_part(AeArena *a, const char *s, size_t len) {
  char *out = (char*)ae_arena_alloc(a, len + 1);
  memcpy(out, s, len);
  out[len] = '\0';
  return out;
}
static inline const char *ae_str_trim(AeArena *a, const char *s) {
  for (size_t n; (n = ae_space(s));) s += n;
  size_t len = strlen(s), end = len;
  while (end) {
    size_t at = end - 1;
    while (at && ((unsigned char)s[at] & 0xC0) == 0x80) --at;
    if (at + ae_space(s + at) != end) break;
    end = at;
  }
  return end == len ? s : ae_str_part(a, s, end);
}
/* The text between two positions of `.len()`. An emoji takes two of them, and half of one is U+FFFD. */
static inline const char *ae_str_slice(AeArena *a, const char *s, int64_t from, int64_t to) {
  int64_t len = ae_str_len(s);
  from = from < 0 ? (from < -len ? 0 : len + from) : from;
  to = to < 0 ? (to < -len ? 0 : len + to) : to > len ? len : to;
  if (from >= to) return "";
  int64_t at = 0;
  size_t n;
  for (; at < from; s += n) at += ae_utf8((const unsigned char*)s, &n) >= 0x10000 ? 2 : 1;
  bool left = at > from, right = false;
  const char *end = s;
  for (; at < to; end += n) {
    int units = ae_utf8((const unsigned char*)end, &n) >= 0x10000 ? 2 : 1;
    if (at + units > to) { right = true; break; }
    at += units;
  }
  size_t size = (size_t)(end - s);
  char *out = (char*)ae_arena_alloc(a, size + 7), *dst = out;
  if (left) { memcpy(dst, "\xEF\xBF\xBD", 3); dst += 3; }
  memcpy(dst, s, size); dst += size;
  if (right) { memcpy(dst, "\xEF\xBF\xBD", 3); dst += 3; }
  *dst = '\0';
  return out;
}
static inline const char *ae_str_at(AeArena *a, const char *s, int64_t index) {
  int64_t len = ae_str_len(s);
  if (index < 0 || index >= len) {
    char text[96];
    snprintf(text, sizeof(text), "there is no character %lld in a text of %lld", (long long)index, (long long)len);
    ae_stop("%s", text);
  }
  return ae_str_slice(a, s, index, index + 1);
}
static inline AeListStr ae_str_chars(AeArena *a, const char *s) {
  AeListStr out = {0};
  for (size_t n; *s; s += n) { ae_utf8((const unsigned char*)s, &n); AE_PUSH(a, out, ae_str_part(a, s, n)); }
  return out;
}
static inline AeListStr ae_str_split(AeArena *a, const char *s, const char *by) {
  AeListStr out = {0};
  size_t skip = strlen(by), n;
  if (!skip) {
    for (; *s; s += n) {
      if (ae_utf8((const unsigned char*)s, &n) < 0x10000) { AE_PUSH(a, out, ae_str_part(a, s, n)); continue; }
      AE_PUSH(a, out, "\xEF\xBF\xBD"); AE_PUSH(a, out, "\xEF\xBF\xBD");
    }
    return out;
  }
  for (const char *next; (next = strstr(s, by)); s = next + skip) AE_PUSH(a, out, ae_str_part(a, s, (size_t)(next - s)));
  AE_PUSH(a, out, s);
  return out;
}
static inline const char *ae_str_repeat(AeArena *a, const char *s, int64_t times) {
  size_t len = strlen(s);
  if (times <= 0 || !len) return "";
  if (times > 536870888 / ae_str_len(s)) ae_stop("%s", "Invalid string length");
  char *out = (char*)ae_arena_alloc(a, len * (size_t)times + 1);
  for (int64_t i = 0; i < times; ++i) memcpy(out + len * (size_t)i, s, len);
  out[len * (size_t)times] = '\0';
  return out;
}
/* A whole number that JavaScript holds exactly. */
static inline bool ae_str_int(AeArena *a, const char *s, int64_t *out) {
  s = ae_str_trim(a, s);
  const char *p = s + (*s == '-'), *digits = p;
  int64_t n = 0;
  while (*p == '0' && p[1] >= '0' && p[1] <= '9') digits = ++p;
  while (*p >= '0' && *p <= '9' && p - digits < 17) n = n * 10 + (*p++ - '0');
  if (p == digits || *p || n > 9007199254740991LL) return false;
  *out = *s == '-' ? -n : n;
  return true;
}
/* Number() of JavaScript, for a text that is not empty. */
static bool ae_number(const char *s, size_t len, double *out) {
  static const char bases[] = "xXoObB";
  const char *base = len > 2 && *s == '0' ? strchr(bases, s[1]) : NULL;
  if (base && *base) {
    int each = base < bases + 2 ? 16 : base < bases + 4 ? 8 : 2;
    *out = 0;
    for (size_t i = 2; i < len; ++i) {
      int digit = ae_hex_val(s[i]);
      if (digit < 0 || digit >= each) return false;
      *out = *out * each + digit;
    }
    return true;
  }
  size_t i = *s == '-' || *s == '+', digits = 0;
  for (; i < len && isdigit((unsigned char)s[i]); ++i) ++digits;
  if (i < len && s[i] == '.') for (++i; i < len && isdigit((unsigned char)s[i]); ++i) ++digits;
  if (!digits) return false;
  if (i < len && (s[i] == 'e' || s[i] == 'E')) {
    ++i;
    if (i < len && (s[i] == '-' || s[i] == '+')) ++i;
    if (i == len) return false;
    while (i < len && isdigit((unsigned char)s[i])) ++i;
  }
  if (i < len) return false;
  *out = strtod(s, NULL);
  return true;
}
static inline bool ae_str_float(AeArena *a, const char *s, double *out) {
  s = ae_str_trim(a, s);
  double n;
  if (!*s || !ae_number(s, strlen(s), &n) || !isfinite(n)) return false;
  *out = n + 0.0;
  return true;
}
static inline const char *ae_quoted(AeArena *a, const char *s) {
  AeStrBuf b;
  ae_sb_init(&b, 64);
  ae_sb_json_str(&b, s);
  const char *text = ae_arena_strdup(a, b.data);
  free(b.data);
  return text;
}
static inline const char *ae_unequal(AeArena *a, const char *label, const char *left, const char *right) {
  const char *text = ae_str_cat(a, ae_str_cat(a, label, "\n  left:  "), left);
  return ae_str_cat(a, ae_str_cat(a, text, "\n  right: "), right);
}
static inline AeListI64 ae_range(AeArena *a, int64_t from, int64_t to, bool past) {
  AeListI64 out = {0};
  if (from > to || (from == to && !past)) return out;
  uint64_t len = (uint64_t)to - (uint64_t)from + past;
  if (len > 4294967295u) ae_stop("%s", "Invalid array length");
  out.data = (int64_t*)ae_arena_alloc(a, len * sizeof(int64_t));
  out.len = out.cap = len;
  for (size_t i = 0; i < len; ++i) out.data[i] = from + (int64_t)i;
  return out;
}
