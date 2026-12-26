/* Bytes of the well-formed UTF-8 character at `s`. Below zero: that many bytes
   are not one, and U+FFFD takes their place, as TextDecoder does. */
static int ae_utf8_step(const unsigned char *s, const unsigned char *end) {
  unsigned char first = 0x80, last = 0xBF;
  int more;
  if (*s < 0x80) return 1;
  if (*s >= 0xC2 && *s <= 0xDF) more = 1;
  else if (*s >= 0xE0 && *s <= 0xEF) { more = 2; if (*s == 0xE0) first = 0xA0; if (*s == 0xED) last = 0x9F; }
  else if (*s >= 0xF0 && *s <= 0xF4) { more = 3; if (*s == 0xF0) first = 0x90; if (*s == 0xF4) last = 0x8F; }
  else return -1;
  for (int i = 1; i <= more; ++i, first = 0x80, last = 0xBF)
    if (s + i >= end || s[i] < first || s[i] > last) return -i;
  return more + 1;
}
/* The same text when it is valid UTF-8, or a repaired copy. */
static const char *ae_utf8_repair(AeArena *a, const char *text, size_t *len) {
  const unsigned char *s = (const unsigned char*)text, *end = s + *len;
  size_t bad = 0;
  while (s < end) {
    int step = ae_utf8_step(s, end);
    if (step < 0) { ++bad; step = -step; }
    s += step;
  }
  if (!bad) return text;
  char *out = (char*)ae_arena_alloc(a, *len + bad * 3 + 1), *dst = out;
  for (s = (const unsigned char*)text; s < end;) {
    int step = ae_utf8_step(s, end);
    if (step < 0) { memcpy(dst, "\xEF\xBF\xBD", 3); dst += 3; s -= step; continue; }
    memcpy(dst, s, (size_t)step); dst += step; s += step;
  }
  *dst = '\0';
  *len = (size_t)(dst - out);
  return out;
}

/* Takes the percent signs out of a part of a URL. In a query, + is a space. */
static char *ae_url_bytes(AeArena *a, const char *s, size_t *len, bool query) {
  char *out = (char*)ae_arena_alloc(a, *len + 1);
  size_t n = 0;
  for (size_t i = 0; i < *len; ++i) {
    int high = s[i] == '%' && i + 2 < *len ? ae_hex_val(s[i + 1]) : -1;
    int low = high >= 0 ? ae_hex_val(s[i + 2]) : -1;
    if (low >= 0) { out[n++] = (char)(high << 4 | low); i += 2; }
    else out[n++] = query && s[i] == '+' ? ' ' : s[i];
  }
  out[n] = '\0';
  *len = n;
  return out;
}
static const char *ae_url_text(AeArena *a, const char *s, size_t len) {
  const char *text = ae_url_bytes(a, s, &len, true);
  return memchr(text, '\0', len) ? ae_has_nul : ae_utf8_repair(a, text, &len);
}
/* A segment with a broken escape stays as it was sent, as decodeURIComponent fails. */
static const char *ae_path_text(AeArena *a, const char *s) {
  bool escaped = false;
  for (const char *p = s; *p; ++p) {
    if (*p != '%') continue;
    if (ae_hex_val(p[1]) < 0 || ae_hex_val(p[2]) < 0) return s;
    escaped = true;
  }
  if (!escaped) return s;
  size_t len = strlen(s);
  const char *text = ae_url_bytes(a, s, &len, false);
  if (memchr(text, '\0', len)) return ae_has_nul;
  return ae_utf8_repair(a, text, &len) == text ? text : s;
}
/* The first query parameter with this name. NULL when there is none. */
static const char *ae_query_param(AeArena *a, const char *query, const char *key) {
  size_t klen = strlen(key);
  for (const char *p = query; p && *p;) {
    size_t len = strcspn(p, "&"), name = strcspn(p, "=&");
    size_t from = name < len ? name + 1 : len;
    if ((name == klen && !memcmp(p, key, klen))
        || (len && memchr(p, '%', name) && !strcmp(ae_url_text(a, p, name), key)))
      return ae_url_text(a, p + from, len - from);
    p += len;
    if (*p) ++p;
  }
  return NULL;
}

/* Values in a path or a query are text. These turn the text into a value. */
static const char *ae_param_wrong(AeArena *a, const char *name, const char *text) {
  return ae_str_cat(a, ae_str_cat(a, "parameter '", name), text);
}
static const char *ae_param_missing(AeArena *a, const char *name) {
  return ae_str_cat(a, ae_str_cat(a, "missing required parameter '", name), "'");
}
static const char *ae_param_Str(AeArena *a, const char *s, const char *name, const char **out) {
  if (!s) return ae_param_missing(a, name);
  *out = s;
  return s == ae_has_nul ? ae_param_wrong(a, name, "' cannot hold the character U+0000") : NULL;
}
static const char *ae_param_I64(AeArena *a, const char *s, const char *name, int64_t *out) {
  if (!s) return ae_param_missing(a, name);
  while (*s && (unsigned char)*s <= 32) ++s;
  const char *p = s + (*s == '-'), *digits = p;
  int64_t n = 0;
  while (*p == '0' && p[1] >= '0' && p[1] <= '9') digits = ++p;
  while (*p >= '0' && *p <= '9' && p - digits < 17) n = n * 10 + (*p++ - '0');
  bool ok = p > digits && n <= 9007199254740991LL;
  while (*p && (unsigned char)*p <= 32) ++p;
  if (!ok || *p) return ae_param_wrong(a, name, "' must be a safe integer");
  *out = *s == '-' ? -n : n;
  return NULL;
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
static const char *ae_param_F64(AeArena *a, const char *s, const char *name, double *out) {
  if (!s) return ae_param_missing(a, name);
  const char *text = ae_str_trim(a, s);
  if (!*text || !ae_number(text, strlen(text), out) || !isfinite(*out)) return ae_param_wrong(a, name, "' must be a number");
  return NULL;
}
static const char *ae_param_Bool(AeArena *a, const char *s, const char *name, bool *out) {
  if (!s) return ae_param_missing(a, name);
  const char *text = ae_str_lower(a, ae_str_trim(a, s));
  *out = !strcmp(text, "true") || !strcmp(text, "1");
  if (!*out && strcmp(text, "false") && strcmp(text, "0")) return ae_param_wrong(a, name, "' must be a boolean");
  return NULL;
}
/* A query parameter as the JSON value that a decoder reads. */
static const char *ae_query_json(AeArena *a, const char *query, const char *key) {
  const char *text = ae_query_param(a, query, key);
  if (!text) return "null";
  if (text == ae_has_nul) return "\"\\u0000\"";
  AeStrBuf b;
  ae_sb_init(&b, strlen(text) + 8);
  ae_sb_json_str(&b, text);
  const char *out = ae_arena_strdup(a, b.data);
  free(b.data);
  return out;
}

#define AE_MAX_BODY 1048576u
static const char ae_not_json[] = "";
/* The JSON value in a request body. NULL when the body is empty. */
static const char *ae_body_json(AeArena *a, const char *body, size_t len) {
  const char *text = ae_utf8_repair(a, body, &len), *end = text + len;
  const char *value = ae_json_ws(text);
  if (value == end) return NULL;
  return ae_json_ok(value, end) ? value : ae_not_json;
}
/* An enum alone in a body may come as it is or under the name of the parameter. */
static const char *ae_enum_body(AeArena *a, const char *json, const char *name) {
  const char *value = json && !ae_json_get(a, json, "_tag") ? ae_json_get(a, json, name) : NULL;
  return value ? value : json;
}
static const char *ae_body_text(AeArena *a, const char *body, size_t len) {
  const char *text = ae_utf8_repair(a, body, &len);
  return memchr(text, '\0', len) ? ae_has_nul : text;
}
static const char *ae_text4(AeArena *a, const char *w, const char *x, const char *y, const char *z) {
  return ae_str_cat(a, ae_str_cat(a, w, x), ae_str_cat(a, y, z));
}
static int ae_error(AeStrBuf *out, int status, const char *message) {
  ae_sb_puts(out, "{\"error\":", 9);
  ae_sb_json_str(out, message);
  ae_sb_putc(out, '}');
  return status;
}
/* Splits {"args": [...]} into its items. */
static const char *ae_rpc_args(AeArena *a, const char *json, const char **args, size_t count) {
  if (json && *json != '{') return "body must be a JSON object like { \"args\": [...] }";
  const char *list = ae_json_get(a, json, "args");
  if (list && *list != '[') return "'args' must be an array";
  size_t given = 0;
  for (const char *p = list ? ae_json_first(list) : NULL; p; p = ae_json_after(p), ++given)
    if (given < count) args[given] = p;
  if (given == count) return NULL;
  char text[96];
  snprintf(text, sizeof(text), "expected %zu argument(s), got %zu", count, given);
  return ae_arena_strdup(a, text);
}
/* A method that returns a Result answers with an Err. The caller already handles it. */
static int ae_rpc_wrong(AeArena *a, AeStrBuf *out, const char *name, const char *wrong, bool result) {
  const char *text = ae_text4(a, "Invalid RPC arguments for ", name, ": ", wrong);
  if (!result) return ae_error(out, 400, text);
  ae_sb_puts(out, "{\"result\":{\"_tag\":\"Err\",", 24);
  ae_sb_puts(out, "\"error\":", 8);
  ae_sb_json_str(out, text);
  ae_sb_puts(out, "}}", 2);
  return 200;
}
