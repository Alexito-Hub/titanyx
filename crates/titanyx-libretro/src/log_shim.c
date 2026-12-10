/*
 * Puente para RETRO_ENVIRONMENT_GET_LOG_INTERFACE.
 *
 * libretro pide una función variádica estilo printf
 * (void log(enum retro_log_level, const char *fmt, ...)). Rust estable no
 * puede DEFINIR funciones variádicas, así que esta capa formatea el mensaje
 * con vsnprintf y se lo pasa ya hecho a Rust. Puede llamarse desde cualquier
 * hilo del núcleo: no guarda estado salvo el puntero al receptor.
 */
#include <stdarg.h>
#include <stdio.h>

typedef void (*titanyx_log_sink_t)(int level, const char *message);

static titanyx_log_sink_t titanyx_sink = 0;

void titanyx_set_log_sink(titanyx_log_sink_t sink) {
    titanyx_sink = sink;
}

void titanyx_log_printf(int level, const char *fmt, ...) {
    char buffer[1024];
    va_list args;
    if (!fmt || !titanyx_sink) {
        return;
    }
    va_start(args, fmt);
    vsnprintf(buffer, sizeof buffer, fmt, args);
    va_end(args);
    buffer[sizeof buffer - 1] = '\0';
    titanyx_sink(level, buffer);
}
