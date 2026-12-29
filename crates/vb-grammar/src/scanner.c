// Where a line ends a statement, where it goes on with a query, and XML.

#include "tree_sitter/alloc.h"
#include "tree_sitter/parser.h"

enum TokenType {
    NEWLINE,
    QUERY_NEWLINE,
    XML_LITERAL,
    END,
    ERROR_SENTINEL,
};

/// How many XML literals may have no end before none is looked for: each is
/// read to the end of the file.
#define MAX_UNENDED 8

/// How many of the file had none so far. The parser puts a scanner back to an
/// earlier state, and what was found out since stays true.
typedef struct {
    unsigned char unended;
} Scanner;

void *tree_sitter_vb_dotnet_external_scanner_create(void) { return ts_calloc(1, sizeof(Scanner)); }

void tree_sitter_vb_dotnet_external_scanner_destroy(void *payload) { ts_free(payload); }

unsigned tree_sitter_vb_dotnet_external_scanner_serialize(void *payload, char *buffer) {
    buffer[0] = (char)((Scanner *)payload)->unended;
    return 1;
}

void tree_sitter_vb_dotnet_external_scanner_deserialize(void *payload, const char *buffer, unsigned length) {
    Scanner *scanner = payload;
    if (length == 0) {
        // Another file.
        scanner->unended = 0;
    } else if ((unsigned char)buffer[0] > scanner->unended) {
        scanner->unended = (unsigned char)buffer[0];
    }
}

static bool is_blank(int32_t c) {
    return c == ' ' || c == '\t' || c == '\f' || c == '\r' || c == 0xA0 || c == 0x3000 || c == 0xFEFF;
}

static bool is_letter(int32_t c) {
    return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || c == '_' || c > 0x7F;
}

static bool is_name(int32_t c) { return is_letter(c) || (c >= '0' && c <= '9'); }

static int32_t lower(int32_t c) { return c >= 'A' && c <= 'Z' ? c + ('a' - 'A') : c; }

#define MAX_WORD 16

/// Reads a word, in lower case; a longer one is cut.
static void read_word(TSLexer *lexer, char word[MAX_WORD]) {
    unsigned len = 0;
    while (is_name(lexer->lookahead)) {
        if (len + 1 < MAX_WORD) {
            word[len++] = lexer->lookahead > 0x7F ? '?' : (char)lower(lexer->lookahead);
        }
        lexer->advance(lexer, false);
    }
    word[len] = 0;
}

static bool is(const char *a, const char *b) {
    while (*a && *a == *b) {
        a++;
        b++;
    }
    return *a == *b;
}

/// Whether a line goes on with a query when it starts here.
static bool goes_on_with_query(TSLexer *lexer) {
    static const char *const WORDS[] = {
        "from",  "aggregate", "let",  "where", "order",    "group", "join",
        "skip",  "take",      "into", "on",    "distinct", "by",    "equals",
    };
    char word[MAX_WORD];
    read_word(lexer, word);
    while (is_blank(lexer->lookahead)) {
        lexer->advance(lexer, false);
    }
    // `from.Close()`, `order = 1` and `Take(2)` name something.
    if (lexer->lookahead == '.' || lexer->lookahead == '=' || lexer->lookahead == '(') {
        return is(word, "where") && lexer->lookahead == '(';
    }
    if (is(word, "select")) {
        read_word(lexer, word);
        return !is(word, "case");
    }
    for (unsigned i = 0; i < sizeof WORDS / sizeof *WORDS; i++) {
        if (is(word, WORDS[i])) {
            return true;
        }
    }
    return false;
}

static bool scan_newline(TSLexer *lexer, const bool *valid) {
    while (is_blank(lexer->lookahead)) {
        lexer->advance(lexer, true);
    }
    if (lexer->lookahead != '\n') {
        return false;
    }
    while (is_blank(lexer->lookahead) || lexer->lookahead == '\n') {
        lexer->advance(lexer, false);
    }
    lexer->mark_end(lexer);
    if (valid[QUERY_NEWLINE] && is_letter(lexer->lookahead) && goes_on_with_query(lexer)) {
        lexer->result_symbol = QUERY_NEWLINE;
        return true;
    }
    lexer->result_symbol = NEWLINE;
    return valid[NEWLINE];
}

/// Whether `End` is all of its statement.
static bool scan_end(TSLexer *lexer) {
    char word[MAX_WORD];
    read_word(lexer, word);
    if (!is(word, "end")) {
        return false;
    }
    lexer->mark_end(lexer);
    while (is_blank(lexer->lookahead)) {
        lexer->advance(lexer, false);
    }
    lexer->result_symbol = END;
    return lexer->eof(lexer) || lexer->lookahead == '\n' || lexer->lookahead == '\'' || lexer->lookahead == ':';
}

/// Reads to just after `end`.
static bool skip_to(TSLexer *lexer, const char *end) {
    unsigned matched = 0;
    while (!lexer->eof(lexer)) {
        int32_t c = lexer->lookahead;
        lexer->advance(lexer, false);
        if (c == end[matched]) {
            matched++;
            if (!end[matched]) {
                return true;
            }
        } else if (!(matched > 0 && c == end[matched - 1])) {
            matched = c == end[0];
        }
    }
    return false;
}

/// Reads code in XML, `<%= … %>`, whose `<` is read, with what XML it has.
static bool skip_code(TSLexer *lexer) {
    int depth = 0;
    while (!lexer->eof(lexer)) {
        int32_t c = lexer->lookahead;
        lexer->advance(lexer, false);
        if (c == '<' && lexer->lookahead == '%') {
            lexer->advance(lexer, false);
            depth++;
        } else if (c == '%' && lexer->lookahead == '>') {
            lexer->advance(lexer, false);
            if (depth-- == 0) {
                return true;
            }
        }
    }
    return false;
}

/// Reads one tag, whose `<` is read: an element's, a comment, `<![CDATA[…]]>`
/// or `<?xml …?>`. Changes how many elements are open.
static bool scan_tag(TSLexer *lexer, int *depth) {
    if (lexer->lookahead == '!') {
        lexer->advance(lexer, false);
        if (lexer->lookahead == '[') {
            return skip_to(lexer, "]]>");
        }
        return skip_to(lexer, lexer->lookahead == '-' ? "-->" : ">");
    }
    if (lexer->lookahead == '?') {
        return skip_to(lexer, "?>");
    }
    if (lexer->lookahead == '%') {
        return skip_code(lexer);
    }
    bool closes = lexer->lookahead == '/';
    if (closes) {
        lexer->advance(lexer, false);
    } else if (!is_letter(lexer->lookahead)) {
        return false;
    }
    int32_t before = 0;
    while (!lexer->eof(lexer) && lexer->lookahead != '>') {
        int32_t c = lexer->lookahead;
        lexer->advance(lexer, false);
        if (c == '"' || c == '\'') {
            while (!lexer->eof(lexer) && lexer->lookahead != c) {
                lexer->advance(lexer, false);
            }
            lexer->advance(lexer, false);
        } else if (c == '<' && lexer->lookahead == '%') {
            if (!skip_code(lexer)) {
                return false;
            }
        }
        before = c;
    }
    if (lexer->eof(lexer)) {
        return false;
    }
    lexer->advance(lexer, false);
    if (closes) {
        *depth -= 1;
    } else if (before != '/') {
        *depth += 1;
    }
    return true;
}

static bool scan_xml(TSLexer *lexer) {
    lexer->advance(lexer, false);
    if (!is_letter(lexer->lookahead) && lexer->lookahead != '!' && lexer->lookahead != '?') {
        return false;
    }
    int depth = 0;
    bool is_prolog = lexer->lookahead == '?';
    if (!scan_tag(lexer, &depth)) {
        return false;
    }
    while (depth > 0 || is_prolog) {
        if (lexer->eof(lexer)) {
            return false;
        }
        int32_t c = lexer->lookahead;
        lexer->advance(lexer, false);
        if (c == '<') {
            if (!scan_tag(lexer, &depth)) {
                return false;
            }
            is_prolog = is_prolog && depth == 0;
        }
    }
    lexer->mark_end(lexer);
    lexer->result_symbol = XML_LITERAL;
    return true;
}

bool tree_sitter_vb_dotnet_external_scanner_scan(void *payload, TSLexer *lexer, const bool *valid) {
    Scanner *scanner = payload;
    if (valid[NEWLINE] || valid[QUERY_NEWLINE]) {
        if (scan_newline(lexer, valid)) {
            return true;
        }
    }
    if (valid[ERROR_SENTINEL]) {
        return false;
    }
    if (valid[XML_LITERAL] || valid[END]) {
        while (is_blank(lexer->lookahead) || lexer->lookahead == '\n') {
            lexer->advance(lexer, true);
        }
        if (valid[XML_LITERAL] && lexer->lookahead == '<') {
            if (scanner->unended >= MAX_UNENDED) {
                return false;
            }
            bool is_read = scan_xml(lexer);
            scanner->unended += !is_read && lexer->eof(lexer);
            return is_read;
        }
        if (valid[END] && lower(lexer->lookahead) == 'e') {
            return scan_end(lexer);
        }
    }
    return false;
}
