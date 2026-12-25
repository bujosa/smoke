
/* auth.hash_password / auth.verify_password / auth.hmac_sha256 / auth.timing_safe_eq.
   Same scrypt parameters and text format as the JavaScript server
   (N=16384, r=8, p=1, 64-byte key, "scrypt$<salt>$<hex>"), so an app keeps its
   accounts when it moves between --target server and --target c. */
enum { AE_SCRYPT_N = 16384, AE_SCRYPT_R = 8, AE_SCRYPT_KEY = 64, AE_SCRYPT_WORDS = 32 * AE_SCRYPT_R };

static inline uint32_t ae_rotl32(uint32_t x, unsigned n) { return (x << n) | (x >> (32u - n)); }

static inline void ae_hex(const uint8_t *in, size_t len, char *out) {
  static const char H[] = "0123456789abcdef";
  for (size_t i = 0; i < len; ++i) { out[i * 2] = H[in[i] >> 4]; out[i * 2 + 1] = H[in[i] & 15]; }
  out[len * 2] = '\0';
}

/* PBKDF2-HMAC-SHA256 with one iteration, as scrypt uses it. */
static inline void ae_pbkdf2_once(const char *pass, const uint8_t *salt, size_t slen, uint8_t *out, size_t olen) {
  uint8_t *msg = (uint8_t*)malloc(slen + 4);
  if (!msg) ae_fail(500);
  memcpy(msg, salt, slen);
  uint8_t block[32];
  for (uint32_t n = 1; olen > 0; ++n) {
    msg[slen] = (uint8_t)(n >> 24); msg[slen + 1] = (uint8_t)(n >> 16);
    msg[slen + 2] = (uint8_t)(n >> 8); msg[slen + 3] = (uint8_t)n;
    ae_hmac_sha256((const uint8_t*)pass, strlen(pass), msg, slen + 4, block);
    size_t take = olen < 32 ? olen : 32;
    memcpy(out, block, take);
    out += take;
    olen -= take;
  }
  free(msg);
}

static inline void ae_salsa8(uint32_t b[16]) {
  uint32_t x[16];
  memcpy(x, b, sizeof(x));
#define AE_QR(a, b, c, d) \
  x[b] ^= ae_rotl32(x[a] + x[d], 7); x[c] ^= ae_rotl32(x[b] + x[a], 9); \
  x[d] ^= ae_rotl32(x[c] + x[b], 13); x[a] ^= ae_rotl32(x[d] + x[c], 18)
  for (int i = 0; i < 4; ++i) {
    AE_QR(0, 4, 8, 12); AE_QR(5, 9, 13, 1); AE_QR(10, 14, 2, 6); AE_QR(15, 3, 7, 11);
    AE_QR(0, 1, 2, 3); AE_QR(5, 6, 7, 4); AE_QR(10, 11, 8, 9); AE_QR(15, 12, 13, 14);
  }
#undef AE_QR
  for (int i = 0; i < 16; ++i) b[i] += x[i];
}

static inline void ae_blockmix(const uint32_t *in, uint32_t *out) {
  uint32_t x[16];
  memcpy(x, in + AE_SCRYPT_WORDS - 16, sizeof(x));
  for (size_t i = 0; i < 2 * AE_SCRYPT_R; ++i) {
    for (size_t j = 0; j < 16; ++j) x[j] ^= in[i * 16 + j];
    ae_salsa8(x);
    memcpy(out + ((i & 1) ? AE_SCRYPT_R + i / 2 : i / 2) * 16, x, sizeof(x));
  }
}

static inline bool ae_scrypt(const char *pass, const char *salt, size_t slen, uint8_t key[AE_SCRYPT_KEY]) {
  uint8_t bytes[AE_SCRYPT_WORDS * 4];
  uint32_t x[AE_SCRYPT_WORDS], y[AE_SCRYPT_WORDS];
  uint32_t *v = (uint32_t*)malloc((size_t)AE_SCRYPT_N * sizeof(x));
  if (!v) return false;
  ae_pbkdf2_once(pass, (const uint8_t*)salt, slen, bytes, sizeof(bytes));
  for (size_t i = 0; i < AE_SCRYPT_WORDS; ++i) {
    const uint8_t *p = bytes + i * 4;
    x[i] = (uint32_t)p[0] | ((uint32_t)p[1] << 8) | ((uint32_t)p[2] << 16) | ((uint32_t)p[3] << 24);
  }
  for (size_t i = 0; i < AE_SCRYPT_N; ++i) {
    memcpy(v + i * AE_SCRYPT_WORDS, x, sizeof(x));
    ae_blockmix(x, y);
    memcpy(x, y, sizeof(x));
  }
  for (size_t i = 0; i < AE_SCRYPT_N; ++i) {
    const uint32_t *pick = v + (x[AE_SCRYPT_WORDS - 16] & (AE_SCRYPT_N - 1)) * AE_SCRYPT_WORDS;
    for (size_t j = 0; j < AE_SCRYPT_WORDS; ++j) x[j] ^= pick[j];
    ae_blockmix(x, y);
    memcpy(x, y, sizeof(x));
  }
  free(v);
  for (size_t i = 0; i < AE_SCRYPT_WORDS; ++i) {
    bytes[i * 4] = (uint8_t)x[i]; bytes[i * 4 + 1] = (uint8_t)(x[i] >> 8);
    bytes[i * 4 + 2] = (uint8_t)(x[i] >> 16); bytes[i * 4 + 3] = (uint8_t)(x[i] >> 24);
  }
  ae_pbkdf2_once(pass, bytes, sizeof(bytes), key, AE_SCRYPT_KEY);
  return true;
}

static inline const char *ae_auth_hash_password(AeArena *a, const char *password) {
  uint8_t raw[16], key[AE_SCRYPT_KEY];
  char salt[33];
  /* Without a random salt or the working memory there is no safe answer. */
  if (!ae_random_bytes(raw, sizeof(raw))) ae_fail(500);
  ae_hex(raw, sizeof(raw), salt);
  if (!ae_scrypt(password ? password : "", salt, 32, key)) ae_fail(500);
  char *out = (char*)ae_arena_alloc(a, 7 + 32 + 1 + AE_SCRYPT_KEY * 2 + 1);
  memcpy(out, "scrypt$", 7);
  memcpy(out + 7, salt, 32);
  out[39] = '$';
  ae_hex(key, sizeof(key), out + 40);
  return out;
}

static inline bool ae_auth_verify_password(const char *password, const char *stored) {
  if (!stored || strncmp(stored, "scrypt$", 7) != 0) return false;
  const char *salt = stored + 7;
  const char *sep = strchr(salt, '$');
  if (!sep || sep == salt || strlen(sep + 1) != AE_SCRYPT_KEY * 2) return false;
  uint8_t key[AE_SCRYPT_KEY];
  char hex[AE_SCRYPT_KEY * 2 + 1];
  if (!ae_scrypt(password ? password : "", salt, (size_t)(sep - salt), key)) ae_fail(500);
  ae_hex(key, sizeof(key), hex);
  return ae_ct_eq(hex, sep + 1, AE_SCRYPT_KEY * 2);
}

static inline const char *ae_auth_hmac_sha256(AeArena *a, const char *secret, const char *payload) {
  uint8_t mac[32];
  if (!secret) secret = "";
  if (!payload) payload = "";
  ae_hmac_sha256((const uint8_t*)secret, strlen(secret), (const uint8_t*)payload, strlen(payload), mac);
  char *out = (char*)ae_arena_alloc(a, 65);
  ae_hex(mac, sizeof(mac), out);
  return out;
}

static inline bool ae_auth_timing_safe_eq(const char *a, const char *b) {
  size_t n = strlen(a ? a : "");
  return n == strlen(b ? b : "") && ae_ct_eq(a ? a : "", b ? b : "", n);
}
