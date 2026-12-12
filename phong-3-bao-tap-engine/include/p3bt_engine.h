#ifndef P3BT_ENGINE_H
#define P3BT_ENGINE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct P3btEngine P3btEngine;

typedef struct P3btEvkeyImportStats {
    size_t imported;
    size_t overwritten_duplicates;
    size_t skipped_malformed;
    size_t skipped_invalid_key;
    size_t dropped_capacity_limit;
    size_t dropped_key_too_long;
} P3btEvkeyImportStats;

/* Instance lifecycle */
P3btEngine* p3bt_engine_new(void);
void p3bt_engine_free(P3btEngine* engine);

/* Keystroke & state processing */
int32_t p3bt_engine_process(
    P3btEngine* engine,
    uint32_t key_code,
    uint8_t* out_buf,
    size_t out_len,
    size_t* actual_len,
    size_t* backspaces,
    size_t* backspaces_bytes
);

int32_t p3bt_engine_backspace(
    P3btEngine* engine,
    uint8_t* out_buf,
    size_t out_len,
    size_t* actual_len,
    size_t* backspaces,
    size_t* backspaces_bytes
);

void p3bt_engine_reset(P3btEngine* engine);
void p3bt_engine_soft_reset(P3btEngine* engine);
void p3bt_engine_suppress_macro(P3btEngine* engine);
int32_t p3bt_engine_feed_context(P3btEngine* engine, const char* text);
int32_t p3bt_engine_at_word_beginning(P3btEngine* engine);

/* Mode & options (0=Telex, 1=SimpleTelex, 2=VNI) */
void p3bt_engine_set_input_method(P3btEngine* engine, int32_t method);
void p3bt_engine_set_viet_mode(P3btEngine* engine, int32_t enabled);
void p3bt_engine_set_options(
    P3btEngine* engine,
    int32_t free_marking,
    int32_t modern_style,
    int32_t spell_check,
    int32_t auto_restore,
    int32_t macro_enabled
);

/* Macros & EVKey import/export */
int32_t p3bt_engine_add_macro(P3btEngine* engine, const char* key, const char* value);
int32_t p3bt_engine_remove_macro(P3btEngine* engine, const char* key);
void p3bt_engine_clear_macros(P3btEngine* engine);
void p3bt_engine_load_macros(P3btEngine* engine, const char* text);
char* p3bt_engine_save_macros(P3btEngine* engine);
void p3bt_engine_free_string(char* s);

size_t p3bt_engine_macro_count(P3btEngine* engine);
int32_t p3bt_engine_add_macro_validated(
    P3btEngine* engine,
    const char* key,
    const char* value,
    uint8_t* err_buf,
    size_t err_len
);
char* p3bt_engine_macros_json(P3btEngine* engine);
int32_t p3bt_engine_import_evkey_bytes(
    P3btEngine* engine,
    const uint8_t* bytes,
    size_t len,
    int32_t commit,
    P3btEvkeyImportStats* stats_out,
    uint8_t* err_buf,
    size_t err_len
);
char* p3bt_engine_export_evkey_macros(P3btEngine* engine, int32_t with_header);

/* Charset conversion */
int32_t p3bt_charset_from_utf8(
    const uint8_t* input,
    size_t input_len,
    int32_t charset_id,
    uint8_t* out_buf,
    size_t out_len,
    size_t* actual_len
);

int32_t p3bt_charset_to_utf8(
    const uint8_t* input,
    size_t input_len,
    int32_t charset_id,
    uint8_t* out_buf,
    size_t out_len,
    size_t* actual_len
);

#ifdef __cplusplus
}
#endif

#endif /* P3BT_ENGINE_H */
