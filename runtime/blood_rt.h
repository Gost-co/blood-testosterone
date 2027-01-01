/* Blood-RS native runtime.
 *
 * All heap objects live in an arena that is freed at process exit. This keeps
 * generated C simple (no use-after-free from missed releases) while the Rust
 * front end performs the static ownership and capability checks.
 */
#ifndef BLOOD_RT_H
#define BLOOD_RT_H

#define _POSIX_C_SOURCE 200809L
#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <stdbool.h>
#include <string.h>
#include <stdarg.h>
#include <math.h>
#include <time.h>
#include <errno.h>

typedef enum {
    BV_UNIT = 0,
    BV_INT,
    BV_FLOAT,
    BV_BOOL,
    BV_STR,
    BV_VEC,
    BV_STRUCT,
    BV_ENUM,
    BV_CLOSURE,
} BKind;

typedef struct BVal BVal;
typedef BVal (*BClosureFn)(BVal *args, size_t nargs, BVal *env);

typedef struct {
    char *ptr;
    size_t len;
} BStr;

typedef struct {
    BVal *items;
    size_t len;
    size_t cap;
} BVec;

typedef struct {
    const char *sname;
    const char **fnames;
    BVal *fields;
    size_t n;
} BRecord;

typedef struct {
    int64_t tag;
    const char *vname;
    BVal *fields;
    size_t n;
} BEnum;

typedef struct {
    BClosureFn fn;
    BVal *env;
    size_t env_n;
} BClosure;

struct BVal {
    BKind kind;
    union {
        int64_t i;
        double f;
        bool b;
        BStr *s;
        BVec *v;
        BRecord *r;
        BEnum *e;
        BClosure *c;
    } as;
};

/* ---------------- arena ---------------- */
typedef struct BBlock {
    struct BBlock *next;
    void *ptr;
} BBlock;

static BBlock *b_blocks = NULL;
static bool b_in_test = false;
static BVal b_error_val;
static bool b_has_error = false;
static bool b_memfs_active = false;
static bool b_deterministic = true;
static int64_t b_sim_clock = 0;
static uint64_t b_rng_state = 0x9e3779b97f4a7c15ULL;

/* Overflow-checked allocation. Any size computation that would wrap
 * SIZE_MAX is rejected instead of silently undersizing the heap block. */
#define B_SIZE_MAX ((size_t)-1)
static int b_size_add_ok(size_t a, size_t b, size_t *out) {
    if (a > B_SIZE_MAX - b) return 0;
    *out = a + b;
    return 1;
}
static int b_size_mul_ok(size_t a, size_t b, size_t *out) {
    if (a != 0 && b > B_SIZE_MAX / a) return 0;
    *out = a * b;
    return 1;
}
static void *b_alloc(size_t n) {
    void *p = calloc(1, n ? n : 1);
    if (!p) { fprintf(stderr, "blood: out of memory\n"); exit(1); }
    BBlock *blk = (BBlock *)malloc(sizeof(BBlock));
    if (!blk) { free(p); fprintf(stderr, "blood: out of memory\n"); exit(1); }
    blk->ptr = p;
    blk->next = b_blocks;
    b_blocks = blk;
    return p;
}
/* Like b_alloc, but fails closed (returns NULL) when the requested size
 * overflows instead of allocating a truncated block. */
static void *b_alloc_checked(size_t n) {
    if (n >= B_SIZE_MAX - 16) return NULL;
    return b_alloc(n);
}

static void b_cleanup(void) {
    BBlock *b = b_blocks;
    while (b) { BBlock *next = b->next; free(b->ptr); free(b); b = next; }
    b_blocks = NULL;
}

static void b_init(void) {
    atexit(b_cleanup);
    b_error_val.kind = BV_UNIT;
}

/* Forward declarations used before their definitions below. */
static BVal b_error_set(const char *tag, BVal payload);
static BVal b_show_struct(BVal v);
static BVal b_show_enum(BVal v);

/* ---------------- constructors ---------------- */
static BVal b_unit(void) { BVal v; v.kind = BV_UNIT; return v; }
static BVal b_int(int64_t i) { BVal v; v.kind = BV_INT; v.as.i = i; return v; }
static BVal b_float(double f) { BVal v; v.kind = BV_FLOAT; v.as.f = f; return v; }
static BVal b_bool(bool b) { BVal v; v.kind = BV_BOOL; v.as.b = b; return v; }

static BVal b_str_n(const char *s, size_t n) {
    BVal v; v.kind = BV_STR;
    BStr *st = (BStr *)b_alloc(sizeof(BStr));
    size_t total;
    if (!b_size_add_ok(n, 1, &total)) {
        fprintf(stderr, "blood: string allocation too large\n");
        exit(1);
    }
    st->ptr = (char *)b_alloc(total);
    if (s && n) memcpy(st->ptr, s, n);
    st->len = n;
    v.as.s = st;
    return v;
}
static BVal b_str(const char *s) { return b_str_n(s ? s : "", s ? strlen(s) : 0); }

static BVal b_vec_cap(size_t cap) {
    BVal v; v.kind = BV_VEC;
    BVec *vec = (BVec *)b_alloc(sizeof(BVec));
    size_t want = cap ? cap : 4;
    size_t bytes;
    if (!b_size_mul_ok(want, sizeof(BVal), &bytes)) {
        fprintf(stderr, "blood: vector allocation too large\n");
        exit(1);
    }
    vec->items = (BVal *)b_alloc(bytes);
    vec->len = 0;
    vec->cap = want;
    v.as.v = vec;
    return v;
}
static BVal b_vec_empty(void) { return b_vec_cap(4); }

static BVal b_vec_push(BVal vec, BVal item) {
    BVec *v = vec.as.v;
    if (v->len >= v->cap) {
        size_t ncap = v->cap <= B_SIZE_MAX / 2 ? v->cap * 2 : B_SIZE_MAX - 8;
        size_t bytes;
        if (!b_size_mul_ok(ncap, sizeof(BVal), &bytes)) {
            fprintf(stderr, "blood: vector allocation too large\n");
            exit(1);
        }
        BVal *ni = (BVal *)b_alloc(bytes);
        memcpy(ni, v->items, v->len * sizeof(BVal));
        v->items = ni;
        v->cap = ncap;
    }
    v->items[v->len++] = item;
    return b_unit();
}

static BVal b_vec_get(BVal vec, int64_t idx) {
    BVec *v = vec.as.v;
    if (idx < 0 || (size_t)idx >= v->len) return b_unit();
    return v->items[idx];
}

static BVal b_vec_filled(BVal n, BVal item) {
    int64_t count = n.kind == BV_INT ? n.as.i : 0;
    if (count < 0) count = 0;
    if ((uint64_t)count > (uint64_t)(B_SIZE_MAX / sizeof(BVal)) / 2) {
        b_error_set("allocation_too_large", b_str("requested vector size overflows memory"));
        return b_vec_empty();
    }
    BVal v = b_vec_cap((size_t)count);
    for (int64_t i = 0; i < count; i++) b_vec_push(v, item);
    return v;
}

static BVal b_record(size_t n, ...) {
    BVal v; v.kind = BV_STRUCT;
    BRecord *r = (BRecord *)b_alloc(sizeof(BRecord));
    r->sname = NULL;
    r->fnames = NULL;
    r->n = n;
    r->fields = (BVal *)b_alloc((n ? n : 1) * sizeof(BVal));
    va_list ap; va_start(ap, n);
    for (size_t i = 0; i < n; i++) r->fields[i] = va_arg(ap, BVal);
    va_end(ap);
    v.as.r = r;
    return v;
}

static BVal b_record_named(const char *sname, size_t n, const char *const *names, ...) {
    BVal v; v.kind = BV_STRUCT;
    BRecord *r = (BRecord *)b_alloc(sizeof(BRecord));
    r->sname = sname;
    r->fnames = (const char **)b_alloc((n ? n : 1) * sizeof(const char *));
    r->n = n;
    r->fields = (BVal *)b_alloc((n ? n : 1) * sizeof(BVal));
    for (size_t i = 0; i < n; i++) r->fnames[i] = names ? names[i] : NULL;
    va_list ap; va_start(ap, names);
    for (size_t i = 0; i < n; i++) r->fields[i] = va_arg(ap, BVal);
    va_end(ap);
    v.as.r = r;
    return v;
}

static BVal b_enum(int64_t tag, size_t n, ...) {
    BVal v; v.kind = BV_ENUM;
    BEnum *e = (BEnum *)b_alloc(sizeof(BEnum));
    e->tag = tag;
    e->vname = NULL;
    e->n = n;
    e->fields = (BVal *)b_alloc((n ? n : 1) * sizeof(BVal));
    va_list ap; va_start(ap, n);
    for (size_t i = 0; i < n; i++) e->fields[i] = va_arg(ap, BVal);
    va_end(ap);
    v.as.e = e;
    return v;
}

static BVal b_enum_named(const char *name, int64_t tag, size_t n, ...) {
    BVal v; v.kind = BV_ENUM;
    BEnum *e = (BEnum *)b_alloc(sizeof(BEnum));
    e->tag = tag;
    e->vname = name;
    e->n = n;
    e->fields = (BVal *)b_alloc((n ? n : 1) * sizeof(BVal));
    va_list ap; va_start(ap, n);
    for (size_t i = 0; i < n; i++) e->fields[i] = va_arg(ap, BVal);
    va_end(ap);
    v.as.e = e;
    return v;
}

static BVal b_closure(BClosureFn fn, BVal *env, size_t env_n) {
    BVal v; v.kind = BV_CLOSURE;
    BClosure *c = (BClosure *)b_alloc(sizeof(BClosure));
    c->fn = fn;
    c->env = env;
    c->env_n = env_n;
    v.as.c = c;
    return v;
}

/* Enum variant registry so `.Variant` can be resolved without full inference. */
typedef struct { const char *name; int64_t tag; size_t nfields; const char *fnames[8]; } BVariant;
static BVariant b_variants[512];
static size_t b_variant_count = 0;

static void b_register_variant(const char *name, int64_t tag, size_t nfields) {
    if (b_variant_count < 512) {
        b_variants[b_variant_count].name = name;
        b_variants[b_variant_count].tag = tag;
        b_variants[b_variant_count].nfields = nfields;
        for (size_t k = 0; k < 8; k++) b_variants[b_variant_count].fnames[k] = NULL;
        b_variant_count++;
    }
}

static void b_register_variant_fields(const char *name, int64_t tag, size_t nfields, const char *const *fnames) {
    b_register_variant(name, tag, nfields);
    if (b_variant_count > 0) {
        BVariant *v = &b_variants[b_variant_count - 1];
        for (size_t k = 0; k < nfields && k < 8; k++) v->fnames[k] = fnames[k];
    }
}

static BVal b_enum_by_name(const char *name, size_t n, ...) {
    for (size_t i = 0; i < b_variant_count; i++) {
        if (strcmp(b_variants[i].name, name) == 0) {
            BVal v; v.kind = BV_ENUM;
            BEnum *e = (BEnum *)b_alloc(sizeof(BEnum));
            e->tag = b_variants[i].tag;
            e->vname = b_variants[i].name;
            e->n = n;
            e->fields = (BVal *)b_alloc((n ? n : 1) * sizeof(BVal));
            va_list ap; va_start(ap, n);
            for (size_t j = 0; j < n; j++) e->fields[j] = va_arg(ap, BVal);
            va_end(ap);
            v.as.e = e;
            return v;
        }
    }
    fprintf(stderr, "blood: unknown enum variant '.%s'\n", name);
    exit(1);
}

/* ---------------- errors ---------------- */
#define B_CHECK_ERR do { if (b_has_error) return b_unit(); } while (0);

static BVal b_error_set(const char *tag, BVal payload) {
    BVal e = b_record(2, b_str(tag), payload);
    b_error_val = e;
    b_has_error = true;
    return b_unit();
}

static BVal b_error_tag(void) {
    if (!b_has_error || b_error_val.kind != BV_STRUCT) return b_str("");
    return b_error_val.as.r->fields[0];
}

static BVal b_error_payload(void) {
    if (!b_has_error || b_error_val.kind != BV_STRUCT) return b_unit();
    return b_error_val.as.r->fields[1];
}

static void b_assert_fail(const char *file, int line, const char *msg) {
    fprintf(stderr, "%s:%d: assertion_failed: %s\n", file, line, msg);
    b_error_set("assertion_failed", b_str(msg));
}

static BVal b_assert(BVal cond, const char *file, int line, const char *msg) {
    if (cond.kind == BV_BOOL && !cond.as.b) {
        b_assert_fail(file, line, msg);
    }
    return b_unit();
}

/* ---------------- accessors ---------------- */
static BVal b_field(BVal v, size_t idx) {
    if (v.kind == BV_STRUCT && idx < v.as.r->n) return v.as.r->fields[idx];
    if (v.kind == BV_ENUM && idx < v.as.e->n) return v.as.e->fields[idx];
    return b_unit();
}

static BVal b_set_field(BVal v, size_t idx, BVal x) {
    if (v.kind == BV_STRUCT && idx < v.as.r->n) v.as.r->fields[idx] = x;
    return b_unit();
}

static BVal b_option_some(BVal x) { return b_enum_named("Some", 1, 1, x); }
static BVal b_option_none(void) { return b_enum_named("None", 0, 0); }

/* ---------------- show / equality ---------------- */
static BVal b_show(BVal v);
static BVal b_show_struct(BVal v);
static BVal b_show_enum(BVal v);

/* Recursion depth guards: Blood values are immutable snapshots, but a program
 * can still build self-referential containers (`xs.push(xs)`), so show/eq
 * track depth and pointer identity instead of recursing forever. */
#define B_SHOW_MAX_DEPTH 64
static int b_show_depth = 0;

static BVal b_show_vec(BVal v) {
    BVec *vec = v.as.v;
    BVal sb = b_str("[");
    char *buf = (char *)b_alloc(sb.as.s->len + 1);
    memcpy(buf, sb.as.s->ptr, sb.as.s->len);
    size_t len = sb.as.s->len;
    for (size_t i = 0; i < vec->len; i++) {
        BVal item = b_show(vec->items[i]);
        const char *sep = i ? ", " : "";
        size_t sl = strlen(sep);
        char *nb = (char *)b_alloc(len + sl + item.as.s->len + 1);
        memcpy(nb, buf, len);
        memcpy(nb + len, sep, sl);
        memcpy(nb + len + sl, item.as.s->ptr, item.as.s->len);
        buf = nb; len += sl + item.as.s->len;
    }
    char *nb = (char *)b_alloc(len + 2);
    memcpy(nb, buf, len);
    nb[len] = ']';
    return b_str_n(nb, len + 1);
}

static BVal b_show(BVal v) {
    char buf[128];
    if (b_show_depth > B_SHOW_MAX_DEPTH) return b_str("...");
    switch (v.kind) {
        case BV_UNIT: return b_str("()");
        case BV_INT: snprintf(buf, sizeof buf, "%lld", (long long)v.as.i); return b_str(buf);
        case BV_FLOAT: snprintf(buf, sizeof buf, "%g", v.as.f); return b_str(buf);
        case BV_BOOL: return b_str(v.as.b ? "true" : "false");
        case BV_STR: return b_str_n(v.as.s->ptr, v.as.s->len);
        case BV_VEC: b_show_depth++; { BVal r = b_show_vec(v); b_show_depth--; return r; }
        case BV_STRUCT: {
            if (b_show_depth > B_SHOW_MAX_DEPTH) return b_str("...");
            b_show_depth++;
            { BVal r = b_show_struct(v); b_show_depth--; return r; }
        }
        case BV_ENUM: {
            if (b_show_depth > B_SHOW_MAX_DEPTH) return b_str("...");
            b_show_depth++;
            { BVal r = b_show_enum(v); b_show_depth--; return r; }
        }
        case BV_CLOSURE: return b_str("<closure>");
    }
    return b_str("");
}

/* (forward declarations live above; definitions follow) */
static BVal b_show_struct(BVal v) {
    BVal sb = b_str("{ ");
            size_t len = sb.as.s->len;
            char *cur = (char *)b_alloc(len + 1);
            memcpy(cur, sb.as.s->ptr, len);
            for (size_t i = 0; i < v.as.r->n; i++) {
                BVal item = b_show(v.as.r->fields[i]);
                const char *sep = i ? ", " : "";
                size_t sl = strlen(sep);
                char *nb = (char *)b_alloc(len + sl + item.as.s->len + 1);
                memcpy(nb, cur, len); memcpy(nb + len, sep, sl);
                memcpy(nb + len + sl, item.as.s->ptr, item.as.s->len);
                cur = nb; len += sl + item.as.s->len;
            }
            char *nb = (char *)b_alloc(len + 3);
            memcpy(nb, cur, len); memcpy(nb + len, " }", 2);
            return b_str_n(nb, len + 2);
}

static BVal b_show_enum(BVal v) {
    BVal sb = b_str(v.as.e->vname ? v.as.e->vname : "<enum>");
            if (!v.as.e->n) return sb;
            size_t len = sb.as.s->len;
            char *cur = (char *)b_alloc(len + 1);
            memcpy(cur, sb.as.s->ptr, len);
            for (size_t i = 0; i < v.as.e->n; i++) {
                BVal item = b_show(v.as.e->fields[i]);
                const char *sep = i ? ", " : "(";
                size_t sl = strlen(sep);
                char *nb = (char *)b_alloc(len + sl + item.as.s->len + 1);
                memcpy(nb, cur, len); memcpy(nb + len, sep, sl);
                memcpy(nb + len + sl, item.as.s->ptr, item.as.s->len);
                cur = nb; len += sl + item.as.s->len;
            }
            char *nb = (char *)b_alloc(len + 2);
            memcpy(nb, cur, len); nb[len] = ')';
            return b_str_n(nb, len + 1);
}

#define B_EQ_MAX_DEPTH 64
static int b_eq_depth = 0;

static bool b_eq(BVal a, BVal b) {
    /* Identity short-circuit also terminates self-referential containers. */
    if (a.kind == b.kind) {
        switch (a.kind) {
            case BV_STR: if (a.as.s == b.as.s) return true; break;
            case BV_VEC: if (a.as.v == b.as.v) return true; break;
            case BV_STRUCT: if (a.as.r == b.as.r) return true; break;
            case BV_ENUM: if (a.as.e == b.as.e) return true; break;
            default: break;
        }
    }
    if (b_eq_depth > B_EQ_MAX_DEPTH) return false;
    if (a.kind == BV_INT && b.kind == BV_INT) return a.as.i == b.as.i;
    if (a.kind == BV_FLOAT && b.kind == BV_FLOAT) return a.as.f == b.as.f;
    if ((a.kind == BV_INT || a.kind == BV_FLOAT) && (b.kind == BV_INT || b.kind == BV_FLOAT)) {
        double x = a.kind == BV_INT ? (double)a.as.i : a.as.f;
        double y = b.kind == BV_INT ? (double)b.as.i : b.as.f;
        return x == y;
    }
    if (a.kind == BV_BOOL && b.kind == BV_BOOL) return a.as.b == b.as.b;
    if (a.kind == BV_STR && b.kind == BV_STR)
        return a.as.s->len == b.as.s->len && memcmp(a.as.s->ptr, b.as.s->ptr, a.as.s->len) == 0;
    if (a.kind == BV_UNIT && b.kind == BV_UNIT) return true;
    if (a.kind == BV_VEC && b.kind == BV_VEC) {
        if (a.as.v->len != b.as.v->len) return false;
        b_eq_depth++;
        bool r = true;
        for (size_t i = 0; i < a.as.v->len; i++)
            if (!b_eq(a.as.v->items[i], b.as.v->items[i])) { r = false; break; }
        b_eq_depth--;
        return r;
    }
    if (a.kind == BV_STRUCT && b.kind == BV_STRUCT) {
        if (a.as.r->n != b.as.r->n) return false;
        b_eq_depth++;
        bool r = true;
        for (size_t i = 0; i < a.as.r->n; i++)
            if (!b_eq(a.as.r->fields[i], b.as.r->fields[i])) { r = false; break; }
        b_eq_depth--;
        return r;
    }
    if (a.kind == BV_ENUM && b.kind == BV_ENUM) {
        if (a.as.e->tag != b.as.e->tag || a.as.e->n != b.as.e->n) return false;
        b_eq_depth++;
        bool r = true;
        for (size_t i = 0; i < a.as.e->n; i++)
            if (!b_eq(a.as.e->fields[i], b.as.e->fields[i])) { r = false; break; }
        b_eq_depth--;
        return r;
    }
    return false;
}

static int64_t b_cmp(BVal a, BVal b) {
    if (a.kind == BV_STR && b.kind == BV_STR) {
        size_t n = a.as.s->len < b.as.s->len ? a.as.s->len : b.as.s->len;
        int c = memcmp(a.as.s->ptr, b.as.s->ptr, n);
        if (c != 0) return c < 0 ? -1 : 1;
        return a.as.s->len < b.as.s->len ? -1 : (a.as.s->len > b.as.s->len ? 1 : 0);
    }
    double x = a.kind == BV_INT ? (double)a.as.i : a.as.f;
    double y = b.kind == BV_INT ? (double)b.as.i : b.as.f;
    return x < y ? -1 : (x > y ? 1 : 0);
}

static BVal b_as_int(BVal v) {
    if (v.kind == BV_INT) return v;
    if (v.kind == BV_FLOAT) return b_int((int64_t)v.as.f);
    if (v.kind == BV_BOOL) return b_int(v.as.b ? 1 : 0);
    return b_int(0);
}

static BVal b_as_float(BVal v) {
    if (v.kind == BV_FLOAT) return v;
    if (v.kind == BV_INT) return b_float((double)v.as.i);
    return b_float(0.0);
}

static bool b_truthy(BVal v) {
    if (v.kind == BV_BOOL) return v.as.b;
    if (v.kind == BV_INT) return v.as.i != 0;
    return false;
}

/* ---------------- errors / Option / Result ---------------- */
static BVal b_propagate(BVal v) {
    if (b_has_error) return b_unit();
    if (v.kind != BV_ENUM) return v;
    const char *vn = v.as.e->vname;
    if (vn && (strcmp(vn, "Err") == 0 || strcmp(vn, "None") == 0)) {
        BVal payload = v.as.e->n ? v.as.e->fields[0] : b_unit();
        return b_error_set(strcmp(vn, "Err") == 0 ? "Err" : "none", payload);
    }
    return v.as.e->n ? v.as.e->fields[0] : b_unit();
}

static BVal b_default(BVal v, BVal fallback) {
    if (b_has_error) { b_has_error = false; return fallback; }
    if (v.kind != BV_ENUM) return v;
    const char *vn = v.as.e->vname;
    if (!vn || strcmp(vn, "Err") == 0 || strcmp(vn, "None") == 0) return fallback;
    return v.as.e->n ? v.as.e->fields[0] : b_unit();
}

/* ---------------- services & stdlib ---------------- */
static void b_stdio_write(BVal v) {
    BVal s = b_show(v);
    fwrite(s.as.s->ptr, 1, s.as.s->len, stdout);
    fflush(stdout);
}

static BVal b_stdio_write_out(BVal v) { b_stdio_write(v); return b_unit(); }

/* Simple in-memory file system for `provide { std.sys.MemFs }`. */
typedef struct { char *path; BVal content; } BMemFile;
static BMemFile b_memfiles[256];
static size_t b_memfile_count = 0;

static BVal b_memfs_read(const char *path) {
    for (size_t i = 0; i < b_memfile_count; i++)
        if (strcmp(b_memfiles[i].path, path) == 0) return b_memfiles[i].content;
    return b_enum_named("Err", 1, 1, b_str("file not found"));
}

static BVal b_memfs_write(const char *path, BVal content) {
    for (size_t i = 0; i < b_memfile_count; i++) {
        if (strcmp(b_memfiles[i].path, path) == 0) {
            b_memfiles[i].content = content;
            return b_unit();
        }
    }
    if (b_memfile_count < 256) {
        char *p = (char *)b_alloc(strlen(path) + 1);
        strcpy(p, path);
        b_memfiles[b_memfile_count].path = p;
        b_memfiles[b_memfile_count].content = content;
        b_memfile_count++;
    }
    return b_unit();
}

static BVal b_fs_read_text(BVal path) {
    BVal ps = b_show(path);
    const char *p = ps.as.s->ptr;
    if (b_memfs_active) return b_memfs_read(p);
    FILE *f = fopen(p, "rb");
    if (!f) return b_enum_named("Err", 1, 1, b_str("cannot open file"));
    if (fseek(f, 0, SEEK_END) != 0) { fclose(f); return b_enum_named("Err", 1, 1, b_str("seek failed")); }
    long n = ftell(f);
    if (n < 0) { fclose(f); return b_enum_named("Err", 1, 1, b_str("tell failed")); }
    rewind(f);
    size_t want;
    if (!b_size_add_ok((size_t)n, 1, &want)) { fclose(f); return b_enum_named("Err", 1, 1, b_str("file too large")); }
    char *buf = b_alloc_checked(want);
    if (!buf) { fclose(f); return b_enum_named("Err", 1, 1, b_str("file too large")); }
    size_t got = fread(buf, 1, (size_t)n, f);
    fclose(f);
    return b_enum_named("Ok", 0, 1, b_str_n(buf, got));
}

static BVal b_fs_write_text(BVal path, BVal text) {
    BVal ps = b_show(path);
    BVal ts = b_show(text);
    if (b_memfs_active) return b_memfs_write(ps.as.s->ptr, ts);
    FILE *f = fopen(ps.as.s->ptr, "wb");
    if (!f) return b_enum_named("Err", 1, 1, b_str("cannot create file"));
    fwrite(ts.as.s->ptr, 1, ts.as.s->len, f);
    fclose(f);
    return b_unit();
}

static BVal b_parse_u64(BVal v) {
    BVal s = b_show(v);
    char *end = NULL;
    errno = 0;
    unsigned long long n = strtoull(s.as.s->ptr, &end, 10);
    if (end == s.as.s->ptr || *end != '\0') return b_enum_named("Err", 1, 1, b_str("invalid u64"));
    if (errno == ERANGE) return b_enum_named("Err", 1, 1, b_str("number out of range"));
    return b_enum_named("Ok", 0, 1, b_int((int64_t)n));
}

static BVal b_text_join(BVal vec, BVal sep) {
    if (vec.kind != BV_VEC) return b_str("");
    BVal s = b_show(sep);
    const char *sp = s.as.s->ptr;
    size_t sl = s.as.s->len;
    size_t total = 0;
    for (size_t i = 0; i < vec.as.v->len; i++) {
        BVal x = b_show(vec.as.v->items[i]);
        if (!b_size_add_ok(total, x.as.s->len, &total)) { b_error_set("allocation_too_large", b_str("join result too large")); return b_str(""); }
        if (i && !b_size_add_ok(total, sl, &total)) { b_error_set("allocation_too_large", b_str("join result too large")); return b_str(""); }
    }
    size_t total_alloc;
    if (!b_size_add_ok(total, 1, &total_alloc)) { b_error_set("allocation_too_large", b_str("join result too large")); return b_str(""); }
    char *buf = (char *)b_alloc(total_alloc);
    size_t pos = 0;
    for (size_t i = 0; i < vec.as.v->len; i++) {
        BVal x = b_show(vec.as.v->items[i]);
        if (i && sl) { memcpy(buf + pos, sp, sl); pos += sl; }
        memcpy(buf + pos, x.as.s->ptr, x.as.s->len);
        pos += x.as.s->len;
    }
    return b_str_n(buf, pos);
}

static BVal b_str_trim(BVal v) {
    BVal s = b_show(v);
    size_t lo = 0, hi = s.as.s->len;
    while (lo < hi && (s.as.s->ptr[lo] == ' ' || s.as.s->ptr[lo] == '\n' || s.as.s->ptr[lo] == '\r' || s.as.s->ptr[lo] == '\t')) lo++;
    while (hi > lo && (s.as.s->ptr[hi-1] == ' ' || s.as.s->ptr[hi-1] == '\n' || s.as.s->ptr[hi-1] == '\r' || s.as.s->ptr[hi-1] == '\t')) hi--;
    return b_str_n(s.as.s->ptr + lo, hi - lo);
}

static BVal b_str_split(BVal v, BVal sep) {
    BVal s = b_show(v), sp = b_show(sep);
    BVal out = b_vec_empty();
    if (!sp.as.s->len) { b_vec_push(out, s); return out; }
    size_t start = 0;
    for (size_t i = 0; i + sp.as.s->len <= s.as.s->len; i++) {
        if (memcmp(s.as.s->ptr + i, sp.as.s->ptr, sp.as.s->len) == 0) {
            b_vec_push(out, b_str_n(s.as.s->ptr + start, i - start));
            i += sp.as.s->len - 1;
            start = i + 1;
        }
    }
    b_vec_push(out, b_str_n(s.as.s->ptr + start, s.as.s->len - start));
    return out;
}

static BVal b_str_chars(BVal v) {
    BVal s = b_show(v);
    BVal out = b_vec_empty();
    for (size_t i = 0; i < s.as.s->len; i++) {
        char c = s.as.s->ptr[i];
        b_vec_push(out, b_str_n(&c, 1));
    }
    return out;
}

static BVal b_vec_sort(BVal vec) {
    if (vec.kind != BV_VEC) return b_unit();
    BVec *v = vec.as.v;
    for (size_t i = 1; i < v->len; i++) {
        BVal key = v->items[i];
        size_t j = i;
        while (j > 0 && b_cmp(v->items[j-1], key) > 0) {
            v->items[j] = v->items[j-1];
            j--;
        }
        v->items[j] = key;
    }
    return b_unit();
}

static BVal b_vec_retain(BVal vec, BVal pred) {
    if (vec.kind != BV_VEC || pred.kind != BV_CLOSURE) return b_unit();
    BVec *v = vec.as.v;
    size_t out = 0;
    for (size_t i = 0; i < v->len; i++) {
        BVal arg = v->items[i];
        BVal r = pred.as.c->fn(&arg, 1, pred.as.c->env);
        if (b_truthy(r)) v->items[out++] = arg;
    }
    v->len = out;
    return b_unit();
}

static BVal b_vec_filter(BVal vec, BVal pred) {
    if (vec.kind != BV_VEC || pred.kind != BV_CLOSURE) return b_vec_empty();
    BVec *v = vec.as.v;
    BVal out = b_vec_empty();
    for (size_t i = 0; i < v->len; i++) {
        BVal arg = v->items[i];
        BVal r = pred.as.c->fn(&arg, 1, pred.as.c->env);
        if (b_truthy(r)) b_vec_push(out, arg);
    }
    return out;
}

/* std.slice free functions (upstream v0.0.29) */
static BVal b_closure_call(BVal cl, BVal *args, size_t n); /* defined below */

static BVal b_vec_map(BVal vec, BVal f) {
    if (vec.kind != BV_VEC || f.kind != BV_CLOSURE) return b_vec_empty();
    BVal out = b_vec_empty();
    for (size_t i = 0; i < vec.as.v->len; i++) {
        BVal arg = vec.as.v->items[i];
        b_vec_push(out, b_closure_call(f, &arg, 1));
    }
    return out;
}

static BVal b_vec_fold(BVal vec, BVal init, BVal f) {
    BVal acc = init;
    if (vec.kind != BV_VEC || f.kind != BV_CLOSURE) return acc;
    for (size_t i = 0; i < vec.as.v->len; i++) {
        BVal args[2];
        args[0] = acc;
        args[1] = vec.as.v->items[i];
        acc = b_closure_call(f, args, 2);
    }
    return acc;
}

static BVal b_vec_first(BVal v) {
    if (v.kind == BV_VEC && v.as.v->len > 0) return b_option_some(v.as.v->items[0]);
    return b_option_none();
}

static BVal b_vec_last(BVal v) {
    if (v.kind == BV_VEC && v.as.v->len > 0) return b_option_some(v.as.v->items[v.as.v->len - 1]);
    return b_option_none();
}

static BVal b_time_millis(void) {
    struct timespec ts;
    clock_gettime(CLOCK_REALTIME, &ts);
    return b_int((int64_t)ts.tv_sec * 1000 + ts.tv_nsec / 1000000);
}

static BVal b_sleep(BVal ms) {
    b_sim_clock += ms.as.i > 0 ? ms.as.i : 0;
    if (!b_deterministic) {
        struct timespec ts;
        int64_t m = ms.as.i > 0 ? ms.as.i : 0;
        ts.tv_sec = m / 1000;
        ts.tv_nsec = (m % 1000) * 1000000;
        nanosleep(&ts, NULL);
    }
    return b_unit();
}

static uint64_t b_rng_next(void) {
    uint64_t x = b_rng_state;
    x ^= x >> 12; x ^= x << 25; x ^= x >> 27;
    b_rng_state = x;
    return x * 2685821657736338717ULL;
}

static BVal b_tape_pick(BVal limit) {
    int64_t n = limit.kind == BV_INT ? limit.as.i : 1000;
    if (n <= 0) return b_int(0);
    return b_int((int64_t)(b_rng_next() % (uint64_t)n));
}

static BVal b_dbg(BVal v) {
    BVal s = b_show(v);
    fprintf(stderr, "dbg: %s\n", s.as.s->ptr);
    return v;
}

static BVal b_closure_call(BVal cl, BVal *args, size_t n) {
    if (cl.kind != BV_CLOSURE) return b_unit();
    return cl.as.c->fn(args, n, cl.as.c->env);
}


/* ---------------- codegen helpers ---------------- */
static BVal b_str_cat(BVal a, BVal b) {
    BVal x = b_show(a), y = b_show(b);
    size_t n;
    size_t n1;
    if (!b_size_add_ok(x.as.s->len, y.as.s->len, &n) || !b_size_add_ok(n, 1, &n1)) {
        fprintf(stderr, "blood: string too large\n");
        exit(1);
    }
    char *p = (char *)b_alloc(n1);
    memcpy(p, x.as.s->ptr, x.as.s->len);
    memcpy(p + x.as.s->len, y.as.s->ptr, y.as.s->len);
    return b_str_n(p, n);
}

/* s.push(t) appends (upstream v0.0.29: strings have no `+`); vec.push keeps working */
static BVal b_push(BVal v, BVal item) {
    if (v.kind == BV_STR) return b_str_cat(v, item);
    return b_vec_push(v, item);
}

static int64_t b_field_index(BVal v, const char *name) {
    if (v.kind != BV_STRUCT || !v.as.r->fnames) return -1;
    for (size_t i = 0; i < v.as.r->n; i++)
        if (v.as.r->fnames[i] && strcmp(v.as.r->fnames[i], name) == 0) return (int64_t)i;
    return -1;
}

static BVal b_field_by_name(BVal v, const char *name) {
    int64_t i = b_field_index(v, name);
    if (i >= 0) return v.as.r->fields[i];
    if (v.kind == BV_ENUM && v.as.e->vname) {
        /* Sole named field or positional field 0 */
        if (v.as.e->n == 1) return v.as.e->fields[0];
    }
    char *end = NULL;
    long idx = strtol(name, &end, 10);
    if (*end == '\0') return b_field(v, (size_t)idx);
    return b_unit();
}

static BVal b_set_field_by_name(BVal v, const char *name, BVal x) {
    int64_t i = b_field_index(v, name);
    if (i >= 0) return b_set_field(v, (size_t)i, x);
    return b_unit();
}

static BVal b_index(BVal base, BVal idx) {
    int64_t i = idx.kind == BV_INT ? idx.as.i : 0;
    if (base.kind == BV_VEC) return b_vec_get(base, i);
    if (base.kind == BV_STR) {
        if (i < 0 || (size_t)i >= base.as.s->len) return b_str("");
        return b_str_n(base.as.s->ptr + i, 1);
    }
    if (base.kind == BV_STRUCT && i >= 0 && (size_t)i < base.as.r->n) return base.as.r->fields[i];
    return b_unit();
}

static BVal b_set_index(BVal base, BVal idx, BVal val) {
    int64_t i = idx.kind == BV_INT ? idx.as.i : 0;
    if (base.kind == BV_VEC && i >= 0 && (size_t)i < base.as.v->len) {
        base.as.v->items[i] = val;
    }
    return b_unit();
}

static const char *b_variant_name(BVal v) {
    if (v.kind == BV_ENUM && v.as.e->vname) return v.as.e->vname;
    return "";
}

static BVal b_enum_field(BVal v, const char *name) {
    if (v.kind != BV_ENUM) return b_unit();
    if (v.as.e->n == 1) return v.as.e->fields[0];
    /* Resolve a field name through the variant registry. */
    for (size_t r = 0; r < b_variant_count; r++) {
        if (b_variants[r].name && v.as.e->vname && strcmp(b_variants[r].name, v.as.e->vname) == 0) {
            for (size_t k = 0; k < b_variants[r].nfields && k < 8; k++) {
                if (b_variants[r].fnames[k] && strcmp(b_variants[r].fnames[k], name) == 0
                    && k < v.as.e->n) return v.as.e->fields[k];
            }
            break;
        }
    }
    char *end = NULL;
    long idx = strtol(name, &end, 10);
    if (*end == '\0' && idx >= 0 && (size_t)idx < v.as.e->n) return v.as.e->fields[idx];
    return b_unit();
}

static BVal b_neg(BVal v) {
    return v.kind == BV_FLOAT ? b_float(-v.as.f) : b_int(-b_as_int(v).as.i);
}
static BVal b_not(BVal v) { return b_bool(!b_truthy(v)); }
static BVal b_add(BVal a, BVal b) {
    if (a.kind == BV_FLOAT || b.kind == BV_FLOAT) return b_float(b_as_float(a).as.f + b_as_float(b).as.f);
    if (a.kind == BV_STR || b.kind == BV_STR) return b_str_cat(a, b);
    return b_int(b_as_int(a).as.i + b_as_int(b).as.i);
}
static BVal b_sub(BVal a, BVal b) {
    if (a.kind == BV_FLOAT || b.kind == BV_FLOAT) return b_float(b_as_float(a).as.f - b_as_float(b).as.f);
    return b_int(b_as_int(a).as.i - b_as_int(b).as.i);
}
static BVal b_mul(BVal a, BVal b) {
    if (a.kind == BV_FLOAT || b.kind == BV_FLOAT) return b_float(b_as_float(a).as.f * b_as_float(b).as.f);
    return b_int(b_as_int(a).as.i * b_as_int(b).as.i);
}
static BVal b_div(BVal a, BVal b) {
    if (a.kind == BV_FLOAT || b.kind == BV_FLOAT) return b_float(b_as_float(a).as.f / b_as_float(b).as.f);
    int64_t d = b_as_int(b).as.i;
    if (d == 0) { b_error_set("division_by_zero", b_str("division by zero")); return b_int(0); }
    return b_int(b_as_int(a).as.i / d);
}
static BVal b_mod(BVal a, BVal b) {
    int64_t d = b_as_int(b).as.i;
    if (d == 0) { b_error_set("division_by_zero", b_str("division by zero")); return b_int(0); }
    return b_int(b_as_int(a).as.i % d);
}
static BVal b_eq_val(BVal a, BVal b) { return b_bool(b_eq(a, b)); }
static BVal b_ne(BVal a, BVal b) { return b_bool(!b_eq(a, b)); }
static BVal b_lt(BVal a, BVal b) { return b_bool(b_cmp(a, b) < 0); }
static BVal b_le(BVal a, BVal b) { return b_bool(b_cmp(a, b) <= 0); }
static BVal b_gt(BVal a, BVal b) { return b_bool(b_cmp(a, b) > 0); }
static BVal b_ge(BVal a, BVal b) { return b_bool(b_cmp(a, b) >= 0); }
static BVal b_and(BVal a, BVal b) { return b_bool(b_truthy(a) && b_truthy(b)); }
static BVal b_or(BVal a, BVal b) { return b_bool(b_truthy(a) || b_truthy(b)); }

typedef struct { int64_t start, end; bool inclusive; } BRange;
static BVal b_range(BVal start, BVal end, bool inclusive) {
    BVal v; v.kind = BV_STRUCT;
    BRecord *r = (BRecord *)b_alloc(sizeof(BRecord));
    r->sname = "Range";
    r->fnames = NULL;
    r->n = 3;
    r->fields = (BVal *)b_alloc(3 * sizeof(BVal));
    r->fields[0] = b_as_int(start);
    r->fields[1] = b_as_int(end);
    r->fields[2] = b_bool(inclusive);
    v.as.r = r;
    return v;
}

static BVal b_vec_len(BVal v) { return b_int(v.kind == BV_VEC ? (int64_t)v.as.v->len : 0); }
static BVal b_len(BVal v) {
    if (v.kind == BV_VEC) return b_int((int64_t)v.as.v->len);
    if (v.kind == BV_STR) return b_int((int64_t)v.as.s->len);
    return b_int(0);
}
static BVal b_race(BVal a, BVal b) {
    if (a.kind != BV_CLOSURE || b.kind != BV_CLOSURE) return b_unit();
    BVal noargs[1] = { b_unit() };
    b_sim_clock = 0;
    BVal ra = a.as.c->fn(noargs, 0, a.as.c->env);
    int64_t ta = b_sim_clock;
    b_sim_clock = 0;
    BVal rb = b.as.c->fn(noargs, 0, b.as.c->env);
    int64_t tb = b_sim_clock;
    return ta <= tb ? ra : rb;
}
static BVal b_str_len(BVal v) { return b_int(v.kind == BV_STR ? (int64_t)v.as.s->len : 0); }
static BVal b_str_is_empty(BVal v) { return b_str_len(v).as.i == 0 ? b_bool(true) : b_bool(false); }
static BVal b_option_is_some(BVal v) { return b_bool(v.kind == BV_ENUM && v.as.e->tag != 0); }
static BVal b_option_is_none(BVal v) { return b_bool(!b_truthy(b_option_is_some(v))); }
static BVal b_unwrap(BVal v) {
    if (v.kind == BV_ENUM && v.as.e->n) return v.as.e->fields[0];
    b_error_set("unwrap_failed", b_str("unwrap on empty Option/Result"));
    return b_unit();
}
static BVal b_text_show(BVal v) { return b_show(v); }
static BVal b_stdio_write_line(BVal v) {
    b_stdio_write(v);
    fputc('\n', stdout);
    fflush(stdout);
    return b_unit();
}
static BVal b_vec_view(BVal v) { return v; }
static BVal b_vec_get_cloned(BVal v, BVal i) {
    if (v.kind != BV_VEC) return b_option_none();
    int64_t idx = b_as_int(i).as.i;
    if (idx < 0 || (size_t)idx >= v.as.v->len) return b_option_none();
    return b_option_some(v.as.v->items[idx]);
}

#endif
