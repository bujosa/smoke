
/* ---- Maps ----
   The entries are one array, in the order JavaScript gives them: keys that are whole
   numbers first, from low to high, then the others as they came. An entry starts with its
   key, so these functions work on the entries of every map.

   A small map has no index and is always in order. A larger one finds its keys with a hash
   table of positions, and puts them in order when somebody reads them all. Every copy of
   the struct shares the index. */
typedef struct {
  uint32_t *slots; /* position + 1, or 0 */
  size_t nslots;   /* a power of two, at least twice the entries */
  uint64_t seed[2];
  bool messy;
} AeMapIndex;
enum { AE_MAP_SMALL = 8 };
#define AE_NO_ENTRY ((size_t)-1)

static inline const char *ae_map_key(const void *data, size_t size, size_t i) {
  return *(const char *const *)((const char *)data + i * size);
}
/* Nobody outside can choose keys that fall in the same place. */
static void ae_map_seed(uint64_t seed[2]) {
  static _Thread_local uint64_t mine[2];
  if (!mine[0]) {
    FILE *f = fopen("/dev/urandom", "rb");
    if (!f || fread(mine, sizeof(mine), 1, f) != 1) mine[1] = (uint64_t)(uintptr_t)&mine ^ (uint64_t)time(NULL);
    if (f) fclose(f);
    mine[0] |= 1;
  }
  seed[0] = mine[0];
  seed[1] = mine[1];
}
/* SipHash-1-3 */
static uint64_t ae_map_hash(const uint64_t seed[2], const char *k) {
  size_t len = strlen(k);
  uint64_t a = seed[0] ^ 0x736f6d6570736575ULL, b = seed[1] ^ 0x646f72616e646f6dULL;
  uint64_t c = seed[0] ^ 0x6c7967656e657261ULL, d = seed[1] ^ 0x7465646279746573ULL;
#define AE_ROTL(x, n) ((x) << (n) | (x) >> (64 - (n)))
#define AE_SIP a += b; b = AE_ROTL(b, 13) ^ a; a = AE_ROTL(a, 32); c += d; d = AE_ROTL(d, 16) ^ c; \
  a += d; d = AE_ROTL(d, 21) ^ a; c += b; b = AE_ROTL(b, 17) ^ c; c = AE_ROTL(c, 32)
  uint64_t word;
  size_t i = 0;
  for (; i + 8 <= len; i += 8) {
    memcpy(&word, k + i, 8);
    d ^= word; AE_SIP; a ^= word;
  }
  word = 0;
  memcpy(&word, k + i, len - i);
  word |= (uint64_t)len << 56;
  d ^= word; AE_SIP; a ^= word;
  c ^= 0xff;
  AE_SIP; AE_SIP; AE_SIP;
#undef AE_SIP
#undef AE_ROTL
  return a ^ b ^ c ^ d;
}
static size_t ae_map_find(const void *data, size_t size, size_t len, const AeMapIndex *index, const char *k) {
  if (!index) {
    for (size_t i = 0; i < len; ++i) if (strcmp(ae_map_key(data, size, i), k) == 0) return i;
    return AE_NO_ENTRY;
  }
  size_t at = ae_map_hash(index->seed, k) & (index->nslots - 1);
  for (; index->slots[at]; at = (at + 1) & (index->nslots - 1)) {
    size_t i = index->slots[at] - 1;
    if (strcmp(ae_map_key(data, size, i), k) == 0) return i;
  }
  return AE_NO_ENTRY;
}
static void ae_map_note(const void *data, size_t size, AeMapIndex *index, size_t i) {
  size_t at = ae_map_hash(index->seed, ae_map_key(data, size, i)) & (index->nslots - 1);
  while (index->slots[at]) at = (at + 1) & (index->nslots - 1);
  index->slots[at] = (uint32_t)(i + 1);
}
/* The last entry is new. Gives the index of the map, which a small one does not have. */
static AeMapIndex *ae_map_added(AeArena *a, void *data, size_t size, size_t len, AeMapIndex *index) {
  int64_t n = ae_key_index(ae_map_key(data, size, len - 1));
  if (!index && len <= AE_MAP_SMALL) {
    size_t at = len - 1;
    while (n >= 0 && at > 0) {
      int64_t before = ae_key_index(ae_map_key(data, size, at - 1));
      if (before >= 0 && before < n) break;
      --at;
    }
    if (at < len - 1) {
      char *entries = data;
      char *moved = ae_arena_alloc(a, size);
      memcpy(moved, entries + (len - 1) * size, size);
      memmove(entries + (at + 1) * size, entries + at * size, (len - 1 - at) * size);
      memcpy(entries + at * size, moved, size);
    }
    return NULL;
  }
  if (len >= UINT32_MAX / 4) abort();
  if (!index) {
    index = ae_arena_alloc(a, sizeof(*index));
    memset(index, 0, sizeof(*index));
    ae_map_seed(index->seed);
  }
  if (n >= 0 && len > 1) {
    int64_t before = ae_key_index(ae_map_key(data, size, len - 2));
    if (before < 0 || before > n) index->messy = true;
  }
  if (len * 2 <= index->nslots) {
    ae_map_note(data, size, index, len - 1);
    return index;
  }
  index->nslots = index->nslots ? index->nslots * 4 : AE_MAP_SMALL * 8;
  index->slots = ae_arena_alloc(a, index->nslots * sizeof(uint32_t));
  memset(index->slots, 0, index->nslots * sizeof(uint32_t));
  for (size_t i = 0; i < len; ++i) ae_map_note(data, size, index, i);
  return index;
}
/* Entry `at` leaves and the ones after it move one place. */
static void ae_map_drop(void *data, size_t size, size_t len, AeMapIndex *index, size_t at) {
  char *entries = data;
  if (index) {
    size_t mask = index->nslots - 1;
    size_t hole = ae_map_hash(index->seed, ae_map_key(data, size, at)) & mask;
    while (index->slots[hole] != at + 1) hole = (hole + 1) & mask;
    for (size_t next = (hole + 1) & mask; index->slots[next]; next = (next + 1) & mask) {
      size_t home = ae_map_hash(index->seed, ae_map_key(data, size, index->slots[next] - 1)) & mask;
      /* It can only move back as far as the place its key asks for. */
      if (((next - home) & mask) < ((next - hole) & mask)) continue;
      index->slots[hole] = index->slots[next];
      hole = next;
    }
    index->slots[hole] = 0;
    for (size_t i = 0; i <= mask; ++i) index->slots[i] -= index->slots[i] > at + 1;
  }
  memmove(entries + at * size, entries + (at + 1) * size, (len - 1 - at) * size);
}
typedef struct { int64_t number; size_t at; } AeMapOrder;
static int ae_map_order(const void *x, const void *y) {
  const AeMapOrder *a = x, *b = y;
  if ((a->number < 0) != (b->number < 0)) return a->number < 0 ? 1 : -1;
  if (a->number != b->number) return a->number < b->number ? -1 : 1;
  return a->at < b->at ? -1 : a->at > b->at;
}
/* Before somebody reads all the entries. */
static void ae_map_tidy(void *data, size_t size, size_t len, AeMapIndex *index) {
  if (!index || !index->messy) return;
  char *entries = data;
  AeMapOrder *order = malloc(len * sizeof(*order));
  char *old = malloc(len * size);
  if (!order || !old) abort();
  for (size_t i = 0; i < len; ++i) order[i] = (AeMapOrder){ ae_key_index(ae_map_key(data, size, i)), i };
  qsort(order, len, sizeof(*order), ae_map_order);
  memcpy(old, entries, len * size);
  for (size_t i = 0; i < len; ++i) memcpy(entries + i * size, old + order[i].at * size, size);
  free(old);
  free(order);
  memset(index->slots, 0, index->nslots * sizeof(uint32_t));
  for (size_t i = 0; i < len; ++i) ae_map_note(data, size, index, i);
  index->messy = false;
}
#define AE_MAP_FIND(m, k) ae_map_find((m).data, sizeof(*(m).data), (m).len, (m).index, k)
#define AE_MAP_TIDY(m) ae_map_tidy((m).data, sizeof(*(m).data), (m).len, (m).index)
