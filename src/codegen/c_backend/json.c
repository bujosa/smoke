
/* JSON text in, typed values out, with the rules and the messages of the
   JavaScript server. A request body goes through ae_json_ok once. The decoders
   then walk it without checking the grammar again. */

static int ae_hex_val(char c) {
  if (c >= '0' && c <= '9') return c - '0';
  if (c >= 'a' && c <= 'f') return c - 'a' + 10;
  if (c >= 'A' && c <= 'F') return c - 'A' + 10;
  return -1;
}
static inline const char *ae_json_ws(const char *p) {
  while (*p == ' ' || *p == '\t' || *p == '\r' || *p == '\n') ++p;
  return p;
}
/* The four digits of a \uXXXX escape, or -1. */
static int ae_json_u4(const char *p) {
  int code = 0;
  for (int i = 0; i < 4; ++i) {
    int digit = ae_hex_val(p[i]);
    if (digit < 0) return -1;
    code = code * 16 + digit;
  }
  return code;
}

static const char *ae_json_string_ok(const char *p) {
  for (++p; *p != '"'; ++p) {
    if ((unsigned char)*p < 0x20) return NULL;
    if (*p != '\\') continue;
    ++p;
    if (*p == 'u') { if (ae_json_u4(p + 1) < 0) return NULL; p += 4; }
    else if (!*p || !strchr("\"\\/bfnrt", *p)) return NULL;
  }
  return p + 1;
}
static const char *ae_json_number_ok(const char *p) {
  if (*p == '-') ++p;
  if (*p == '0') ++p;
  else if (*p >= '1' && *p <= '9') { while (*p >= '0' && *p <= '9') ++p; }
  else return NULL;
  if (*p == '.') {
    if (*++p < '0' || *p > '9') return NULL;
    while (*p >= '0' && *p <= '9') ++p;
  }
  if (*p == 'e' || *p == 'E') {
    ++p;
    if (*p == '+' || *p == '-') ++p;
    if (*p < '0' || *p > '9') return NULL;
    while (*p >= '0' && *p <= '9') ++p;
  }
  return p;
}
#define AE_JSON_DEPTH 1024
/* Whether the text up to `end` is exactly one JSON value. */
static bool ae_json_ok(const char *p, const char *end) {
  uint64_t lists[AE_JSON_DEPTH / 64];
  unsigned depth = 0;
  bool key = false;
  for (;;) {
    p = ae_json_ws(p);
    if (key) {
      if (*p != '"' || !(p = ae_json_string_ok(p))) return false;
      p = ae_json_ws(p);
      if (*p != ':') return false;
      p = ae_json_ws(p + 1);
      key = false;
    }
    if (*p == '{' || *p == '[') {
      bool list = *p == '[';
      p = ae_json_ws(p + 1);
      if (*p == (list ? ']' : '}')) ++p;
      else {
        if (depth == AE_JSON_DEPTH) return false;
        uint64_t bit = (uint64_t)1 << (depth % 64);
        if (list) lists[depth / 64] |= bit; else lists[depth / 64] &= ~bit;
        ++depth;
        key = !list;
        continue;
      }
    }
    else if (*p == '"') { if (!(p = ae_json_string_ok(p))) return false; }
    else if (!strncmp(p, "true", 4) || !strncmp(p, "null", 4)) p += 4;
    else if (!strncmp(p, "false", 5)) p += 5;
    else if (!(p = ae_json_number_ok(p))) return false;
    for (;;) {
      p = ae_json_ws(p);
      if (!depth) return p == end;
      bool list = lists[(depth - 1) / 64] >> ((depth - 1) % 64) & 1;
      if (*p == ',') { ++p; key = !list; break; }
      if (*p != (list ? ']' : '}')) return false;
      ++p;
      --depth;
    }
  }
}

static const char *ae_json_skip_val(const char *p) {
  p = ae_json_ws(p);
  int depth = 0;
  do {
    if (*p == '"') {
      for (++p; *p && *p != '"'; ++p) if (*p == '\\' && p[1]) ++p;
      if (*p) ++p;
    }
    else if (*p == '{' || *p == '[') { ++depth; ++p; }
    else if (*p == '}' || *p == ']') { if (depth) { --depth; ++p; } }
    else if (depth && (*p == ',' || *p == ':')) ++p;
    else while (*p && !strchr(",:{}[]\" \t\r\n", *p)) ++p;
    if (depth) p = ae_json_ws(p);
  } while (depth && *p);
  return p;
}

/* U+0000 ends a C text, so a value that has one is refused instead of cut. */
static const char ae_has_nul[] = "\xEF\xBF\xBD";
#define AE_NO_NUL "a text cannot hold the character U+0000"

/* The characters of the JSON string that starts at `p`. */
static const char *ae_json_text(AeArena *a, const char *p) {
  const char *start = ++p;
  bool plain = true;
  for (; *p && *p != '"'; ++p) if (*p == '\\' && p[1]) { plain = false; ++p; }
  size_t len = (size_t)(p - start);
  char *out = (char*)ae_arena_alloc(a, len + 1), *dst = out;
  if (plain) { memcpy(out, start, len); out[len] = '\0'; return out; }
  for (const char *s = start; s < p; ++s) {
    if (*s != '\\') { *dst++ = *s; continue; }
    ++s;
    switch (*s) {
      case 'n': *dst++ = '\n'; continue;
      case 'r': *dst++ = '\r'; continue;
      case 't': *dst++ = '\t'; continue;
      case 'b': *dst++ = '\b'; continue;
      case 'f': *dst++ = '\f'; continue;
      case 'u': break;
      default: *dst++ = *s; continue;
    }
    int code = ae_json_u4(s + 1);
    if (code < 0) { *dst++ = 'u'; continue; }
    if (code == 0) return ae_has_nul;
    s += 4;
    if (code >= 0xD800 && code < 0xE000) {
      int low = code < 0xDC00 && s[1] == '\\' && s[2] == 'u' ? ae_json_u4(s + 3) : -1;
      if (low >= 0xDC00 && low < 0xE000) { code = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00); s += 6; }
      else code = 0xFFFD;
    }
    if (code < 0x80) *dst++ = (char)code;
    else {
      int more = code < 0x800 ? 1 : code < 0x10000 ? 2 : 3;
      *dst++ = (char)((0xF00 >> (more + 1) & 0xFF) | code >> 6 * more);
      while (more--) *dst++ = (char)(0x80 | (code >> 6 * more & 0x3F));
    }
  }
  *dst = '\0';
  return out;
}

static const char *ae_json_first(const char *list) {
  const char *p = ae_json_ws(list + 1);
  return !*p || *p == ']' ? NULL : p;
}
static const char *ae_json_after(const char *item) {
  const char *p = ae_json_ws(ae_json_skip_val(item));
  if (*p != ',') return NULL;
  p = ae_json_ws(p + 1);
  return *p ? p : NULL;
}
typedef struct { const char *key; size_t len; const char *value; } AeJsonPair;
/* Reads one pair of an object. `p` is after the brace or after the last value. */
static const char *ae_json_pair(AeArena *a, const char *p, AeJsonPair *out) {
  p = ae_json_ws(p);
  if (*p == ',') p = ae_json_ws(p + 1);
  if (*p != '"') return NULL;
  const char *quote = p, *end = ae_json_skip_val(p);
  out->key = quote + 1;
  out->len = end > quote + 1 ? (size_t)(end - quote) - 2 : 0;
  if (memchr(out->key, '\\', out->len)) {
    out->key = ae_json_text(a, quote);
    out->len = strlen(out->key);
  }
  p = ae_json_ws(end);
  if (*p != ':') return NULL;
  out->value = ae_json_ws(p + 1);
  return ae_json_skip_val(out->value);
}
#define AE_KEY_IS(pair, name) ((pair).len == sizeof(name) - 1 && !memcmp((pair).key, name, sizeof(name) - 1))
/* The value of a key. A repeated key keeps its last value, as in JSON.parse. */
static const char *ae_json_get(AeArena *a, const char *object, const char *key) {
  const char *found = NULL;
  size_t len = strlen(key);
  AeJsonPair pair;
  if (!object || *object != '{') return NULL;
  for (const char *p = object + 1; (p = ae_json_pair(a, p, &pair));)
    if (pair.len == len && !memcmp(pair.key, key, len)) found = pair.value;
  return found;
}
static bool ae_json_is(AeArena *a, const char *value, const char *text) {
  return value && *value == '"' && !strcmp(ae_json_text(a, value), text);
}
/* A field of a JSON object as text: strings without quotes, the rest as written. */
static const char *ae_json_field(AeArena *a, const char *body, const char *key) {
  if (!body) return NULL;
  const char *value = ae_json_get(a, ae_json_ws(body), key);
  if (!value) return NULL;
  if (*value == '"') return ae_json_text(a, value);
  size_t len = (size_t)(ae_json_skip_val(value) - value);
  char *out = (char*)ae_arena_alloc(a, len + 1);
  memcpy(out, value, len);
  out[len] = '\0';
  return out;
}

/* Where a value is, to name it in an error: order.items[2].price */
typedef struct AeAt { const struct AeAt *up; const char *name; size_t index; } AeAt;
static void ae_at_write(AeStrBuf *b, const AeAt *at) {
  if (at->up) ae_at_write(b, at->up);
  if (at->name) {
    if (at->up) ae_sb_putc(b, '.');
    ae_sb_puts(b, at->name, strlen(at->name));
  } else {
    ae_sb_putc(b, '[');
    ae_sb_i64(b, (int64_t)at->index);
    ae_sb_putc(b, ']');
  }
}
/* A decoder returns NULL, or the text that says what is wrong. `at` is NULL for
   text the program stored itself: what does not fit there stays empty. */
static const char *ae_json_wrong(AeArena *a, const AeAt *at, const char *text) {
  if (!at) return NULL;
  AeStrBuf b;
  ae_sb_init(&b, 96);
  ae_at_write(&b, at);
  ae_sb_puts(&b, ": ", 2);
  ae_sb_puts(&b, text, strlen(text));
  const char *out = ae_arena_strdup(a, b.data);
  free(b.data);
  return out;
}
static const char *ae_json_kind(const char *v) {
  if (!v) return "undefined";
  switch (*v) {
    case 'n': return "null";
    case '[': return "List";
    case '{': return "object";
    case '"': return "String";
    case 't': case 'f': return "Bool";
  }
  double number = strtod(v, NULL);
  return isfinite(number) && floor(number) == number ? "Int" : "Float";
}
static const char *ae_dec_wrong(AeArena *a, const AeAt *at, const char *wanted, const char *v) {
  if (!at) return NULL;
  const char *kind = ae_json_kind(v);
  char text[256];
  snprintf(text, sizeof(text), "expected %s, got %s", wanted, kind);
  return ae_json_wrong(a, at, text);
}

#define AE_SAFE_INT 9007199254740991.0
static const char *ae_dec_I64(AeArena *a, const char *v, const AeAt *at, int64_t *out) {
  *out = 0;
  if (!v || (*v != '-' && !(*v >= '0' && *v <= '9'))) return ae_dec_wrong(a, at, "Int", v);
  const char *p = v + (*v == '-'), *digits = p;
  int64_t n = 0;
  while (*p >= '0' && *p <= '9' && p - digits < 18) n = n * 10 + (*p++ - '0');
  if (strchr(".eE", *p) && *p) {
    double d = strtod(v, NULL);
    if (!isfinite(d) || floor(d) != d) return ae_dec_wrong(a, at, "Int", v);
    if (fabs(d) > AE_SAFE_INT) return ae_json_wrong(a, at, "this number is too large for an Int");
    *out = (int64_t)d;
    return NULL;
  }
  if (at && ((*p >= '0' && *p <= '9') || n > (int64_t)AE_SAFE_INT)) return ae_json_wrong(a, at, "this number is too large for an Int");
  *out = at ? (*v == '-' ? -n : n) : (int64_t)strtoll(v, NULL, 10);
  return NULL;
}
static const char *ae_dec_F64(AeArena *a, const char *v, const AeAt *at, double *out) {
  *out = 0;
  if (!v || (*v != '-' && !(*v >= '0' && *v <= '9'))) return ae_dec_wrong(a, at, "Float", v);
  double d = strtod(v, NULL);
  if (!isfinite(d)) return ae_dec_wrong(a, at, "Float", v);
  *out = d;
  return NULL;
}
static const char *ae_dec_Bool(AeArena *a, const char *v, const AeAt *at, bool *out) {
  *out = v && *v == 't';
  return v && (*v == 't' || *v == 'f') ? NULL : ae_dec_wrong(a, at, "Bool", v);
}
static const char *ae_dec_Str(AeArena *a, const char *v, const AeAt *at, const char **out) {
  *out = "";
  if (!v || *v != '"') return ae_dec_wrong(a, at, "String", v);
  const char *text = ae_json_text(a, v);
  if (text == ae_has_nul) return ae_json_wrong(a, at, AE_NO_NUL);
  *out = text;
  return NULL;
}
