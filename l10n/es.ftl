# Mediarr — Español (es)

# Page titles
title_app = Mediarr
title_discover = Explorar — Mediarr
title_movies = Películas — Mediarr
title_movie = Película — Mediarr
title_tv = Series — Mediarr
title_series = Serie — Mediarr
title_library = Biblioteca — Mediarr
title_requests = Solicitudes — Mediarr
title_activity = Actividad — Mediarr
title_login = Iniciar sesión — Mediarr
title_register = Registrarse — Mediarr
title_admin_users = Usuarios — Mediarr Admin
title_admin_status = Sistema y configuración — Mediarr Admin

# Navigation & shell
nav_discover = Explorar
nav_movies = Películas
nav_tv = Series
nav_library = Biblioteca
nav_requests = Solicitudes
nav_activity = Actividad
nav_admin = Administración
nav_users = Usuarios
nav_system = Sistema
role_admin = Administrador
role_member = Miembro
action_sign_out = Cerrar sesión
search_placeholder = Buscar películas y series...
ui_language_label = Idioma

# Status badges
status_available = Disponible
status_partial = Parcial
status_downloading = Descargando
status_completed = Completado
status_approved = Aprobado
status_pending = Pendiente
status_requested = Solicitado
status_declined = Rechazado
status_failed = Fallido
status_unmonitored = Sin seguimiento

# Common media terms
media_movie = Película
media_series = Serie
media_no_poster = Sin póster
media_no_synopsis = No hay sinopsis disponible.
media_back_discover = Volver a Explorar
media_browse_discover = Ir a Explorar
media_all = Todo
media_pending = Pendiente
media_minutes = { $count } min
media_seasons_count =
    { $count ->
        [one] { $count } temporada
       *[other] { $count } temporadas
    }
media_episodes_count =
    { $count ->
        [one] { $count } episodio
       *[other] { $count } episodios
    }
media_season_n = Temporada { $number }
media_episode_n = Episodio { $number }

# Discover & search
discover_featured = Destacado
discover_view_details = Ver detalles
discover_trending_movies = Películas en tendencia
discover_trending_tv = Series en tendencia
discover_this_week = Esta semana
discover_tmdb_missing = No se ha configurado la clave API de TMDB. Añade tu clave bajo [metadata.tmdb] en config.toml para activar Explorar.
search_tmdb_missing = Configura [metadata.tmdb].api_key en config.toml para buscar.
search_results_for = Resultados de búsqueda para «{ $query }»
search_clear = Limpiar
search_close = Cerrar
search_searching = Buscando en TMDB...
search_prompt_hint = Escribe al menos 2 caracteres para buscar películas y series en TMDB.
search_hint_navigate = Navegar
search_hint_open = Abrir
search_hint_close = Cerrar
search_no_results = Ninguna película o serie coincide con tu búsqueda.

# Auth (Login & Register)
login_subtitle = Inicia sesión en tu biblioteca multimedia
login_signed_out = Has cerrado sesión.
login_first_time = Configuración inicial: todavía no existen usuarios. Crea la cuenta inicial de Administrador a continuación.
login_continue_with = Continuar con { $provider }
login_or = o
login_identifier = Correo o nombre de usuario
login_password = Contraseña
login_submit = Iniciar sesión
login_need_account = ¿Necesitas una cuenta?
login_create_admin = Crear cuenta de administrador
login_register = Registrarse
login_local_disabled = El inicio de sesión con contraseña local está desactivado; inicia sesión con OIDC
login_invalid_credentials = Correo/usuario o contraseña incorrectos

register_title_admin = Crear cuenta de administrador
register_title_user = Crear cuenta
register_subtitle_admin = El primer usuario registrado se convierte automáticamente en Administrador.
register_subtitle_user = Únete a Mediarr para solicitar películas y series.
register_disabled = El registro público está desactivado en config.toml. Pide acceso a un administrador o inicia sesión con OIDC.
register_email = Correo electrónico
register_username = Nombre de usuario
register_password = Contraseña (mín. 8 caracteres)
register_submit = Crear cuenta
register_have_account = ¿Ya tienes una cuenta?

# Movies & TV index / Library
movies_subtitle = Películas registradas en tu carpeta de biblioteca configurada.
movies_empty_all = Aún no hay películas registradas. Solicita una desde Explorar para empezar.
movies_empty_filtered = Ninguna película coincide con este filtro de estado.
tv_subtitle = Series registradas en tu carpeta de biblioteca configurada.
tv_empty_all = Aún no hay series registradas. Solicita una desde Explorar para empezar.
tv_empty_filtered = Ninguna serie coincide con este filtro de estado.
library_subtitle = Películas y series registradas en tus carpetas de biblioteca configuradas.
library_scan_button = Escanear bibliotecas
library_scan_local_button = Escanear bibliotecas locales
library_series_empty = Aún no hay series registradas.
library_scan_done =
    Escaneo completado: { $movies ->
        [one] { $movies } película
       *[other] { $movies } películas
    } y { $episodes ->
        [one] { $episodes } episodio
       *[other] { $episodes } episodios
    } encontrados.

# Movie & TV detail
movie_load_error = No se pudo cargar la película desde TMDB: { $error }
tv_load_error = No se pudo cargar la serie desde TMDB: { $error }
season_load_error = No se pudieron cargar los episodios de la Temporada { $season } desde TMDB: { $error }
library_path_prefix = Biblioteca
movie_note_placeholder = Nota opcional (p. ej. 4K preferido)
movie_request_auto = Solicitar y descargar
movie_request_submit = Solicitar película
movie_hide_releases = Ocultar lanzamientos
movie_search_prowlarr = Buscar en Prowlarr
movie_req_downloading = ¡Solicitud aprobada automáticamente y enviada a qBittorrent!
movie_req_approved = Solicitud aprobada automáticamente. Puedes elegir un lanzamiento manualmente en Prowlarr.
movie_req_available = La película ya está disponible en tu biblioteca.
movie_req_pending = Solicitud de película enviada; esperando aprobación de un administrador.

tv_request_seasons_title = Solicitar temporadas
tv_request_seasons_hint = Solicita temporadas completas abajo o selecciona episodios individuales en la lista de episodios.
tv_note_placeholder = Nota opcional...
tv_episodes_note_placeholder = Nota opcional para los episodios seleccionados...
tv_all_seasons_available = Todas las temporadas disponibles
tv_request_seasons_auto = Solicitar temporadas y descargar
tv_request_seasons_submit = Solicitar temporadas seleccionadas
tv_episodes_heading = Episodios
tv_search_whole_season = Buscar temporada completa ({ $code })
tv_search_episode = Buscar { $code }
tv_request_episodes_auto = Solicitar episodios y descargar
tv_request_episodes_submit = Solicitar episodios seleccionados
tv_select_required = Selecciona al menos una temporada o episodio para solicitar
tv_req_downloading = ¡Solicitud de serie aprobada automáticamente y enviada a qBittorrent!
tv_req_approved = Solicitud de serie aprobada automáticamente. Elige lanzamientos abajo si lo necesitas.
tv_req_pending = Solicitud de serie enviada; esperando aprobación de un administrador.
grab_sent = Enviado «{ $title }» a qBittorrent

# Prowlarr releases table
releases_title = Lanzamientos en Prowlarr
releases_subtitle = Resultados torrent ordenados según tus reglas de config.toml, preferencias de idioma y semillas.
releases_none = No se encontraron lanzamientos torrent en Prowlarr.
releases_none_query = No se encontraron lanzamientos torrent en Prowlarr para esta consulta.
releases_col_release = Lanzamiento
releases_col_indexer = Indexador
releases_col_size = Tamaño
releases_col_seeds = Semillas
releases_col_score = Puntuación
releases_col_action = Acción
releases_grab = Descargar
releases_rejected = Rechazado
releases_multi_season = Multitemporada
releases_season_pack = Pack de temporada
releases_episode_target = { $code } · Episodio
releases_season_target = Temporada { $season } · Temporada completa
releases_prowlarr_error = Error al buscar en Prowlarr: { $error }
releases_tmdb_error = Error al consultar TMDB: { $error }
releases_searching = Buscando en los indexadores de Prowlarr...
releases_close = Cerrar

# Media audio & dub languages
lang_original_badge = Original: { $lang }
lang_audio_label = Audio: { $summary }
lang_source_global = Predeterminado global
lang_source_override = Ajuste personalizado
lang_dual_badge = Dual/Multi
lang_strict_badge = Estricto
lang_panel_title = Idioma de audio y doblaje
lang_panel_hint = Personaliza la prioridad de audio y doblaje para este título. «Idioma original» se resuelve automáticamente al idioma original de TMDB.
lang_priority_1 = 1.ª prioridad
lang_priority_2 = 2.ª prioridad
lang_priority_3 = 3.ª prioridad
lang_none_option = Ninguno
lang_dual_option = Priorizar audio Dual / Multi
lang_strict_option = Modo estricto de idioma
lang_inherit_default = Heredar valor global
lang_enabled = Activado
lang_disabled = Desactivado
lang_strict_on = Estricto (exigir coincidencia)
lang_strict_off = Permitir original como respaldo
lang_save_override = Guardar ajuste
lang_reset_default = Restablecer valor global
lang_override_saved = Ajuste de idioma de audio guardado.
lang_override_reset = Ajuste de idioma restablecido al valor global.
lang_tag_dual = DUAL
lang_tag_multi = MULTI
lang_tag_vose = VOSE

# Requests page
requests_subtitle_admin = Revisa, aprueba o descarga automáticamente solicitudes de películas y series.
requests_subtitle_user = Sigue el estado de tus solicitudes de películas y series.
requests_empty = Ninguna solicitud coincide con este filtro todavía.
requests_by = Solicitado por
requests_seasons_prefix = Temporadas:
requests_episodes_prefix = Episodios:
requests_reviewed_by = Revisado por { $reviewer }
requests_approve_grab = Aprobar y descargar
requests_retry_grab = Reintentar descarga
requests_approve = Aprobar
requests_decline = Rechazar
requests_delete = Eliminar
requests_msg_approved = Solicitud aprobada
requests_msg_declined = Solicitud rechazada
requests_msg_removed = Solicitud eliminada

# Activity page
activity_subtitle = Progreso de descargas en qBittorrent e importaciones automáticas.
activity_sync = Sincronizar qBittorrent
activity_empty = Aún no hay descargas registradas.
activity_pack = Pack { $code }
activity_indexer = Indexador: { $name }
activity_size = Tamaño: { $size }
activity_qbit = qBit: { $state }
activity_import_now = Importar ahora
activity_remove = Quitar
activity_cancel_remove = Cancelar y quitar
activity_msg_synced = Estado de descargas sincronizado con qBittorrent
activity_msg_not_found = Descarga no encontrada
activity_msg_imported =
    { $count ->
        [one] Se importó { $count } archivo
       *[other] Se importaron { $count } archivos
    }
activity_msg_removed = Entrada de descarga eliminada

# Admin Users
admin_users_subtitle = Gestiona cuentas de usuario, roles y permisos de autoaprobación por tipo de medio.
admin_users_create_heading = Crear usuario
admin_users_add = Añadir usuario
admin_users_col_user = Usuario
admin_users_col_permissions = Permisos
admin_users_col_actions = Acciones
admin_users_role_user = Usuario
admin_users_auto_movies = Autoaprobar películas
admin_users_auto_tv = Autoaprobar series
admin_users_save = Guardar
admin_users_you = Tú
admin_users_created = Usuario «{ $username }» creado
admin_users_updated = Permisos de usuario actualizados
admin_users_cannot_delete_self = No puedes eliminar tu propia cuenta
admin_users_deleted = Usuario eliminado

# Admin System
admin_status_subtitle = Estado de integraciones y configuración de solo lectura cargada desde config.toml (secretos ocultos).
admin_status_tmdb = Metadatos TMDB
admin_status_prowlarr = Prowlarr (Torrents)
admin_status_qbit = qBittorrent Web
admin_status_oidc = Autenticación OIDC
admin_status_ntfy = Notificaciones ntfy
admin_status_ntfy_config = Notificaciones ntfy
admin_status_ntfy_disabled = Desactivado
admin_status_ntfy_test = Enviar notificación de prueba
admin_status_ntfy_test_sent = Notificación de prueba enviada a ntfy
admin_status_jellyfin = Jellyfin
admin_status_jellyfin_config = Sincronización con Jellyfin
admin_status_jellyfin_disabled = Desactivado
admin_status_jellyfin_refresh = Actualizar biblioteca de Jellyfin
admin_status_jellyfin_refreshed = Actualización de biblioteca de Jellyfin iniciada
admin_status_healthy = Activo
admin_status_disabled = Desactivado
admin_status_offline = Desconectado
health_tmdb_connected = Conectado a la API de TMDB
health_disabled_local_auth = Desactivado (modo de cuentas locales)
health_connected_detail = Conectado ({ $detail })
health_api_key_missing = Clave API no configurada en config.toml
health_url_or_api_key_missing = URL o clave API no configuradas en config.toml
health_url_or_topic_missing = URL o tema no configurados en config.toml
health_url_missing = URL no configurada en config.toml

# Auth validation & OIDC errors
auth_err_invalid_email = Introduce una dirección de correo válida
auth_err_invalid_username = El nombre de usuario debe tener entre 2 y 32 caracteres
auth_err_password_too_short = La contraseña debe tener al menos 8 caracteres
auth_err_local_reg_disabled = El registro local está desactivado en config.toml
auth_err_public_reg_disabled = El registro público está desactivado en config.toml
auth_err_already_registered = El correo o nombre de usuario ya está registrado
oidc_err_disabled = La autenticación OIDC no está activada en config.toml
oidc_err_invalid_callback = Parámetros de respuesta OIDC no válidos
oidc_err_missing_code = Falta el código de autorización o el estado del proveedor OIDC
oidc_err_denied = Inicio de sesión cancelado o denegado: { $detail }
oidc_err_failed = Error al iniciar sesión con OIDC: { $detail }
oidc_err_login = Error de acceso OIDC: { $detail }

# HTTP error pages
error_404_title = Página no encontrada
error_404_body = La página solicitada no existe o ha sido movida.
error_400_title = Solicitud no válida
error_400_body = La URL o el parámetro de la solicitud no es válido.
error_403_title = Acceso denegado
error_403_body = No tienes permiso para acceder a esta página.
error_500_title = Algo ha salido mal
error_500_body = Mediarr ha encontrado un error inesperado en el servidor. Revisa los registros para más detalles.
admin_status_movies_ratio = Películas (Disp. / Total)
admin_status_series_episodes = Series / Episodios disponibles
admin_status_pending_active = Pendientes / Descargas activas
admin_status_config_heading = Configuración activa de config.toml
admin_status_server_addr = Dirección del servidor
admin_status_auth_mode = Modo de autenticación
admin_status_oidc_redirect = URI de redirección OIDC
admin_status_sqlite = Base de datos SQLite
admin_status_movies_dir = Carpeta de películas
admin_status_tv_dir = Carpeta de series
admin_status_import_mode = Modo de importación
admin_status_prowlarr_url = URL de Prowlarr (solo torrents)
admin_status_qbit_url = URL de qBittorrent
admin_status_scoring_rules = Reglas de puntuación cargadas
admin_status_rules_count =
    { $count ->
        [one] { $count } regla
       *[other] { $count } reglas
    }
admin_status_audio_languages = Idiomas de audio predeterminados
admin_status_auth_local_oidc = Local + OIDC ({ $provider })
admin_status_auth_oidc_only = Solo OIDC ({ $provider })
admin_status_auth_local = Cuentas locales
admin_status_auth_none = Ninguno
admin_status_tv_monitor_run = Buscar episodios nuevos
admin_status_tv_monitor_done = Monitor de series finalizado: { $discovered } episodio(s) nuevo(s) encontrado(s), { $grabbed } torrent(s) enviado(s).
admin_status_tv_monitor_config = Monitor de episodios de series
admin_status_tv_monitor_enabled = Activado (metadatos: { $refresh }m, búsqueda: { $search }m, retraso emisión: { $delay }d)
admin_status_tv_monitor_disabled = Desactivado
library_remove_button = Eliminar de la biblioteca
library_remove_modal_title = ¿Eliminar { $title } de la biblioteca?
library_remove_modal_desc = Esto elimina el título, su estado de monitorización y las solicitudes asociadas en Mediarr.
library_remove_local_files_label = Eliminar también los archivos locales del disco
library_remove_local_files_warning = Elimina permanentemente los archivos de vídeo y subtítulos registrados en tu carpeta de biblioteca (las carpetas vacías se limpiarán).
library_remove_local_files_count = { $count } archivo(s) local(es) registrado(s) en disco.
library_remove_no_local_files = No hay archivos locales registrados en disco.
library_remove_cancel = Cancelar
library_remove_confirm = Eliminar
library_removed_db_only = Se eliminó { $title } de tu biblioteca (archivos locales conservados).
library_removed_with_files = Se eliminó { $title } de tu biblioteca y se borraron { $files } archivo(s) local(es).

# TV automatic tracking & monitoring
tv_tracking_badge = Siguiendo
tv_tracking_panel_title = Seguimiento automático de episodios
tv_tracking_panel_hint = Descubre automáticamente nuevas temporadas y episodios en TMDB y descárgalos en cuanto se emitan.
tv_tracking_active = Seguimiento activo
tv_tracking_inactive = Sin seguimiento
tv_tracking_mode_label = Episodios faltantes
tv_tracking_mode_all = Todos los faltantes + futuros
tv_tracking_mode_future = Solo episodios futuros
tv_track_button = Seguir serie
tv_untrack_button = Dejar de seguir
tv_search_missing_button = Buscar faltantes ahora
tv_season_monitor_on = Monitorizar temporada
tv_season_monitor_off = Dejar de monitorizar
tv_episode_monitor_on = Monitorizar
tv_episode_monitor_off = Monitorizado
tv_tracked_all_flash = Siguiendo «{ $title }» (todos los episodios faltantes y futuros). Búsqueda en segundo plano iniciada.
tv_tracked_future_flash = Siguiendo «{ $title }» (solo episodios futuros y nuevas temporadas).
tv_untracked_flash = Se desactivó el seguimiento automático de «{ $title }».
tv_season_monitored_flash = Monitorizando temporada { $season }. Búsqueda en segundo plano iniciada para episodios ya emitidos.
tv_season_unmonitored_flash = Se dejó de monitorizar la temporada { $season }.
tv_episode_monitored_flash = Monitorizando { $code }. Se buscará en segundo plano si ya fue emitido.
tv_episode_unmonitored_flash = Se dejó de monitorizar { $code }.
tv_search_missing_done = Se buscaron { $searched } episodio(s) pendientes; { $grabbed } torrent(s) descargado(s).
tv_search_missing_none = No hay episodios emitidos pendientes de búsqueda ahora mismo.

# Discover tabs & recommendations
discover_tab_trending = Tendencias
discover_tab_for_you = Para ti
discover_tab_popular = Populares
discover_tab_upcoming = Próximos
discover_tab_top_rated = Mejor valorados
discover_popular_movies = Películas populares
discover_popular_tv = Series populares
discover_upcoming_movies = Próximos estrenos
discover_on_the_air_tv = Series en emisión
discover_top_rated_movies = Películas mejor valoradas
discover_top_rated_tv = Series mejor valoradas
discover_for_you_featured = Elegido para ti
discover_for_you_movies = Películas recomendadas
discover_for_you_tv = Series recomendadas
discover_for_you_movies_hint =
    { $count ->
        [one] Basado en { $count } película de tu biblioteca
       *[other] Basado en { $count } películas de tu biblioteca
    }
discover_for_you_tv_hint =
    { $count ->
        [one] Basado en { $count } serie de tu biblioteca
       *[other] Basado en { $count } series de tu biblioteca
    }
discover_for_you_empty_title = Añade títulos para recibir recomendaciones
discover_for_you_empty_body = Cuando tengas películas o series en tu biblioteca o solicitudes, Mediarr analizará tu colección para sugerirte nuevos títulos que aún no tienes.
discover_for_you_none = No se encontraron nuevas sugerencias fuera de tu biblioteca actual. Prueba a explorar Tendencias o añade algunos títulos más.
discover_for_you_browse_trending = Ver tendencias
discover_because_one = Porque tienes { $title }
discover_because_two = Porque tienes { $first } y { $second }
discover_because_many = Porque tienes { $first } + { $extra } más
detail_recommendations = Títulos similares recomendados

# Library / Movies / TV filter, sort & pagination
filter_title_placeholder = Filtrar por título...
sort_recent = Actualizados recientemente
sort_title = Título (A–Z)
sort_year_desc = Año (más reciente)
sort_year_asc = Año (más antiguo)
filter_apply = Aplicar
pagination_prev = Anterior
pagination_next = Siguiente
pagination_page = Página { $page } de { $total }

# Calendar
title_calendar = Calendario — Mediarr
nav_calendar = Calendario
calendar_subtitle = Próximos estrenos y emisiones recientes de películas y episodios monitorizados.
calendar_empty = No hay estrenos o emisiones programadas en los próximos 45 días.
calendar_today = Hoy
calendar_window_hint = Mostrando últimos 7 días y próximos 45 días
calendar_ical_heading = Suscripción iCalendar (.ics)
calendar_ical_hint = Suscríbete desde Apple Calendar, Google Calendar o Thunderbird usando tu enlace privado.
calendar_ical_download = Descargar .ics
calendar_ical_rotate = Regenerar token
calendar_ical_rotated = Token de calendario regenerado. Los enlaces anteriores han sido revocados.

# Activity live, blocklist & manual import
activity_live_badge = En vivo
activity_blocklist_retry = Bloquear y reintentar
activity_manual_import = Importación manual
activity_blocklist_heading = Lanzamientos bloqueados
activity_blocklist_empty = No hay lanzamientos bloqueados.
activity_blocklist_remove = Desbloquear
activity_msg_blocklisted_grabbed = Lanzamiento bloqueado y reemplazo «{ $title }» enviado a qBittorrent.
activity_msg_blocklisted_none = Lanzamiento bloqueado; no se encontró ningún reemplazo válido ahora mismo.
activity_msg_unblocked = Lanzamiento eliminado de la lista de bloqueo.
manual_import_title = Importación manual
manual_import_subtitle = Asigna los archivos de vídeo descargados a la película o episodios exactos antes de importarlos.
manual_import_back = Volver a Actividad
manual_import_col_file = Archivo
manual_import_col_size = Tamaño
manual_import_col_season = Temporada
manual_import_col_episode = Episodio
manual_import_col_include = Importar
manual_import_submit = Importar archivos seleccionados
manual_import_no_files = No se encontraron archivos de vídeo en esta ruta de descarga.
manual_import_skip = Omitir

# Quality profiles, badges, movie monitoring & release filter
quality_panel_title = Perfil de calidad
quality_panel_hint = Selecciona un perfil de calidad de config.toml para este título.
quality_profile_default = Predeterminado global
quality_profile_save = Guardar perfil
quality_profile_saved = Perfil de calidad actualizado.
quality_current_label = Calidad: { $quality }
movie_monitor_on = Monitorizar película
movie_monitor_off = Monitorizando
movie_monitored_flash = Monitorizando «{ $title }». Mediarr buscará automáticamente tras su estreno.
movie_unmonitored_flash = Se dejó de monitorizar «{ $title }».
releases_blocklisted = Bloqueado
releases_filter_placeholder = Filtrar lanzamientos (p. ej. 2160p, HEVC, Dual)...
releases_hide_rejected = Ocultar rechazados
releases_filter_all = Todos
admin_status_quality_profiles = Perfiles de calidad
admin_status_monitor_all_done = Monitor finalizado: { $discovered } ep(s) nuevo(s), { $tv_grabbed } serie(s) y { $movie_grabbed } película(s) descargada(s).

# Límite de intentos
error_429_title = Demasiadas solicitudes
error_429_body = Demasiados intentos de autenticación. Espera unos minutos e inténtalo de nuevo.
