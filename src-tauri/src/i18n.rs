//! Translations. English is the source language: every string on screen is
//! written in English and passed through [`tr`] (or [`trf!`] when it has
//! `{placeholders}`), which looks up the current language's version.
//!
//! The language follows the system unless the user picks one (stored in
//! `AppData::lang`). A test checks that every `tr("…")` / `trf!("…")` in the
//! source has a Spanish entry, so nothing is left in English by accident.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::LazyLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    En,
    Es,
}

static LANG: AtomicU8 = AtomicU8::new(0);

pub fn lang() -> Lang {
    match LANG.load(Ordering::Relaxed) {
        1 => Lang::Es,
        _ => Lang::En,
    }
}

/// Apply the saved choice: "en", "es", or "" for the system language.
pub fn apply(choice: &str) {
    let l = match choice {
        "en" => Lang::En,
        "es" => Lang::Es,
        _ => system(),
    };
    LANG.store(if l == Lang::Es { 1 } else { 0 }, Ordering::Relaxed);
}

/// The system's language, if Folio speaks it (English otherwise).
pub fn system() -> Lang {
    let tag = crate::platform::locale().unwrap_or_default().to_ascii_lowercase();
    if tag.starts_with("es") { Lang::Es } else { Lang::En }
}

/// The current language's version of an English UI string.
pub fn tr(en: &'static str) -> &'static str {
    match lang() {
        Lang::En => en,
        Lang::Es => ES.get(en).copied().unwrap_or(en),
    }
}

/// Fill `{name}` placeholders in a (translated) template.
pub fn fill(template: &str, args: &[(&str, &dyn std::fmt::Display)]) -> String {
    let mut out = template.to_string();
    for (k, v) in args {
        out = out.replace(&format!("{{{k}}}"), &v.to_string());
    }
    out
}

/// `trf!("Added {n} PDFs", n = count)`: translate, then fill placeholders.
#[macro_export]
macro_rules! trf {
    ($s:literal $(, $k:ident = $v:expr)* $(,)?) => {
        $crate::i18n::fill($crate::i18n::tr($s), &[$((stringify!($k), &$v as &dyn std::fmt::Display)),*])
    };
}

/// A tooltip with its keyboard shortcut: "Save (Ctrl+S)". Phones have no
/// keyboard shortcuts, so there it is just the label.
pub fn tip(label: &'static str, keys: &str) -> String {
    let label = tr(label);
    if crate::platform::is_mobile() {
        label.to_string()
    } else if cfg!(target_os = "macos") {
        format!("{label} ({})", keys.replace("Ctrl", "Cmd"))
    } else {
        format!("{label} ({keys})")
    }
}

/// Spanish, keyed by the English text. Friendly, short, "tú".
static ES: LazyLock<HashMap<&'static str, &'static str>> = LazyLock::new(|| {
    [
        // Library
        ("Library", "Biblioteca"),
        ("All documents", "Todos los documentos"),
        ("All", "Todos"),
        ("Unsorted", "Sin tema"),
        ("Topics", "Temas"),
        ("Tags", "Etiquetas"),
        ("TOPICS", "TEMAS"),
        ("TAGS", "ETIQUETAS"),
        ("Continue reading", "Seguir leyendo"),
        ("Page {page} of {pages} · {pct}%", "Página {page} de {pages} · {pct}%"),
        ("Page {page} of {pages}", "Página {page} de {pages}"),
        ("Page {p} / {n}", "Página {p} / {n}"),
        ("Page {p}", "Página {p}"),
        ("Page", "Página"),
        ("Search", "Buscar"),
        ("Search…", "Buscar…"),
        ("Nothing here yet", "Aún no hay nada"),
        ("No matches", "Sin resultados"),
        ("Try other words", "Prueba con otras palabras"),
        ("Add PDFs, or file some here from a card's menu", "Agrega PDFs, o mueve alguno aquí desde el menú de una tarjeta"),
        ("Grouped by topic", "Agrupados por tema"),
        ("One grid", "Todo junto"),
        ("Sidebar", "Barra lateral"),
        ("Add PDFs", "Agregar PDFs"),
        ("Open a PDF", "Abrir un PDF"),
        ("Add to library", "Agregar a la biblioteca"),
        ("A calm place to read and keep your PDFs", "Un lugar tranquilo para leer y guardar tus PDFs"),
        ("Open a PDF to read, or build a library, o algo.", "Abre un PDF para leer, o arma una biblioteca, or sum."),
        ("or drop PDFs here", "o suelta PDFs aquí"),
        ("Drop one PDF to open it, or more to add them", "Suelta un PDF para abrirlo, o varios para agregarlos"),
        ("{n} PDF", "{n} PDF"),
        ("{n} PDFs", "{n} PDF"),
        ("{n} topic", "{n} tema"),
        ("{n} topics", "{n} temas"),
        ("{n} tag", "{n} etiqueta"),
        ("{n} tags", "{n} etiquetas"),
        ("{size} · {n} topics", "{size} · {n} temas"),
        ("missing", "falta"),
        ("Open", "Abrir"),
        ("Rename", "Cambiar nombre"),
        ("Remove from library", "Quitar de la biblioteca"),
        ("New topic…", "Tema nuevo…"),
        ("No topics yet", "Aún no hay temas"),
        ("No tags yet", "Aún no hay etiquetas"),
        ("Colour", "Color"),
        ("Delete topic", "Borrar tema"),
        ("Delete tag", "Borrar etiqueta"),
        ("Delete “{name}”?", "¿Borrar “{name}”?"),
        ("It's empty.", "Está vacío."),
        ("Your PDF stays in the library.", "Tu PDF se queda en la biblioteca."),
        ("Its {n} PDFs stay in the library.", "Sus {n} PDFs se quedan en la biblioteca."),
        ("New topic", "Tema nuevo"),
        ("Topic name", "Nombre del tema"),
        ("New tag", "Etiqueta nueva"),
        ("Tag name", "Nombre de la etiqueta"),
        ("Create", "Crear"),
        ("Cancel", "Cancelar"),
        ("Delete", "Borrar"),
        ("Rename document", "Cambiar nombre"),
        ("Rename topic", "Renombrar tema"),
        ("Remove “{name}”?", "¿Quitar “{name}”?"),
        ("The file stays on your device.", "El archivo se queda en tu dispositivo."),
        ("Remove", "Quitar"),
        ("Your documents stay. Only the tag goes.", "Tus documentos se quedan. Solo se va la etiqueta."),
        ("Name", "Nombre"),
        ("Export library", "Exportar biblioteca"),
        ("Import library", "Importar biblioteca"),
        ("Library exported", "Biblioteca exportada"),
        ("Library imported", "Biblioteca importada"),
        ("Export failed", "No se pudo exportar"),
        ("Import failed", "No se pudo importar"),
        ("1 PDF added", "1 PDF agregado"),
        ("1 match", "1 resultado"),
        ("{n} PDFs added", "{n} PDFs agregados"),
        ("Already in your library", "Ya está en tu biblioteca"),
        ("{a} added, {d} already there", "{a} agregados, {d} ya estaban"),
        ("Add 1 PDF", "Agregar 1 PDF"),
        ("Add {n} PDFs", "Agregar {n} PDFs"),
        ("Pick PDFs to add", "Elige PDFs para agregar"),
        // Appearance & language
        ("Theme", "Tema"),
        ("Dark", "Oscuro"),
        ("Light", "Claro"),
        ("Sepia", "Sepia"),
        ("Accent colour", "Color de énfasis"),
        ("Gold", "Dorado"),
        ("Teal", "Verde azulado"),
        ("Slate", "Pizarra"),
        ("Language", "Idioma"),
        ("System", "Sistema"),
        ("Page colour", "Color de página"),
        ("Normal", "Normal"),
        ("Night", "Noche"),
        // Reader
        ("Contents", "Índice"),
        ("CONTENTS", "ÍNDICE"),
        ("Pages", "Páginas"),
        ("No contents", "Sin índice"),
        ("Try the Pages tab", "Prueba la pestaña Páginas"),
        ("Save", "Guardar"),
        ("Save into the PDF", "Guardar en el PDF"),
        ("Nothing to save", "Nada que guardar"),
        ("Save a copy", "Guardar una copia"),
        ("Save a copy…", "Guardar una copia…"),
        ("Saving…", "Guardando…"),
        ("Saved “{name}”", "Se guardó “{name}”"),
        ("Couldn't save “{name}”", "No se pudo guardar “{name}”"),
        ("Try “Save a copy” instead.", "Prueba “Guardar una copia”."),
        ("Unsaved", "Sin guardar"),
        ("Saved in Folio. Save to write them into the PDF.", "Guardados en Folio. Guarda para escribirlos en el PDF."),
        ("Find", "Buscar"),
        ("Find…", "Buscar…"),
        ("Find in document", "Buscar en el documento"),
        ("Searching…", "Buscando…"),
        ("{c} of {n}", "{c} de {n}"),
        ("{n} matches", "{n} resultados"),
        ("Previous", "Anterior"),
        ("Next", "Siguiente"),
        ("Close", "Cerrar"),
        ("More", "Más"),
        ("Undo", "Deshacer"),
        ("Redo", "Rehacer"),
        ("Undone", "Deshecho"),
        ("Redone", "Rehecho"),
        ("Zoom in", "Acercar"),
        ("Zoom out", "Alejar"),
        ("Fit width", "Ajustar al ancho"),
        ("Fit page", "Página completa"),
        ("Rotate left", "Girar a la izquierda"),
        ("Rotate right", "Girar a la derecha"),
        ("Width", "Ancho"),
        ("Whole page", "Página"),
        ("Move", "Mover"),
        ("Select", "Seleccionar"),
        ("Highlight", "Resaltar"),
        ("Select some text", "Selecciona texto"),
        ("Copy", "Copiar"),
        ("Copied", "Copiado"),
        ("Delete this highlight?", "¿Borrar este resaltado?"),
        ("Ctrl+Z brings it back.", "Ctrl+Z lo recupera."),
        ("Delete highlight", "Borrar resaltado"),
        ("(highlight)", "(resaltado)"),
        ("Opening…", "Abriendo…"),
        ("Back to page {n}", "Volver a la página {n}"),
        ("Share", "Compartir"),
        ("Dismiss", "Descartar"),
        ("Note", "Nota"),
        ("Text box", "Cuadro de texto"),
        ("Type the text…", "Escribe el texto…"),
        ("Edit text", "Editar texto"),
        ("Delete text box", "Eliminar cuadro de texto"),
        ("Delete this text box?", "¿Eliminar este cuadro de texto?"),
        ("Small text", "Texto pequeño"),
        ("Medium text", "Texto mediano"),
        ("Large text", "Texto grande"),
        ("Note on a highlight", "Nota en un resaltado"),
        ("Write a note…", "Escribe una nota…"),
        ("Add note", "Añadir nota"),
        ("Edit note", "Editar nota"),
        ("Delete note", "Eliminar nota"),
        ("Remove note", "Quitar la nota"),
        ("Delete this note?", "¿Eliminar esta nota?"),
        ("Notes and highlights ({n})", "Notas y resaltados ({n})"),
        ("No notes or highlights yet", "Aún no hay notas ni resaltados"),
        ("Drag over text with the marker, or tap the page with the note or text tool.", "Arrastra sobre el texto con el marcador, o toca la página con la herramienta de notas o de texto."),
        ("Copy file", "Copiar archivo"),
        ("Show in folder", "Mostrar en la carpeta"),
        ("Paste it into a chat, an email or a folder", "Pégalo en un chat, un correo o una carpeta"),
        ("File copied. Paste it into a chat, an email or a folder.", "Archivo copiado. Pégalo en un chat, un correo o una carpeta."),
        ("Couldn't copy the file, so here it is in its folder.", "No se pudo copiar el archivo; aquí está en su carpeta."),
        ("Couldn't share the file", "No se pudo compartir el archivo"),
        ("Sharing the saved file", "Se comparte el archivo guardado"),
        ("Showing the saved file", "Se muestra el archivo guardado"),
        ("Highlights not saved into the PDF yet aren't included.", "Los resaltados que aún no se guardaron en el PDF no se incluyen."),
        ("Settings", "Ajustes"),
        ("Rename the file too", "Renombrar también el archivo"),
        ("Couldn't rename the file", "No se pudo renombrar el archivo"),
        ("That name can't be used for a file.", "Ese nombre no sirve para un archivo."),
        ("“{name}” is already in that folder.", "“{name}” ya está en esa carpeta."),
        ("Page number on the handle", "Número de página en la barra"),
        ("See all ({n})", "Ver todo ({n})"),
        ("Hide", "Ocultar"),
        ("Show", "Mostrar"),
        ("Full screen", "Pantalla completa"),
        ("Leave full screen", "Salir de pantalla completa"),
        ("Appearance", "Apariencia"),
        ("Interface size", "Tamaño de la interfaz"),
        ("Reading", "Lectura"),
        ("Scroll speed", "Velocidad de desplazamiento"),
        ("Slow", "Lenta"),
        ("Fast", "Rápida"),
        ("Smooth scrolling", "Desplazamiento suave"),
        ("Ask before deleting", "Preguntar antes de borrar"),
        ("Data folder", "Carpeta de datos"),
        ("Connecting to Drive…", "Conectando con Drive…"),
        ("Not set up on this device.", "No está configurado en este equipo."),
        ("Not connected.", "Sin conectar."),
        ("Connected as {who}", "Conectado como {who}"),
        ("Browse Drive", "Ver Drive"),
        ("Connect", "Conectar"),
        ("About", "Acerca de"),
        ("Free and open source, under the MIT licence.", "Libre y de código abierto, con licencia MIT."),
        ("Can't open this PDF", "No se puede abrir este PDF"),
        ("File not found", "No se encontró el archivo"),
        // Files
        ("Can't open this folder", "No se puede abrir esta carpeta"),
        ("Folio can't see your files yet", "Folio aún no puede ver tus archivos"),
        ("Let Folio see your PDFs", "Deja que Folio vea tus PDFs"),
        ("Folio needs file access to open your PDFs.", "Folio necesita acceso a tus archivos para abrir tus PDFs."),
        ("Allow access", "Permitir acceso"),
        ("Nothing here", "No hay nada aquí"),
        ("Downloads", "Descargas"),
        ("Documents", "Documentos"),
        ("Phone", "Teléfono"),
        ("Home", "Inicio"),
        // Errors from saving and opening
        ("This PDF has a password. Folio can't open those yet.", "Este PDF tiene contraseña. Folio aún no puede abrirlos."),
        ("This PDF is signed. Saving into it would break the signature, so save a copy.", "Este PDF está firmado. Guardar en él rompería la firma, así que guarda una copia."),
        ("Couldn't write the PDF ({e})", "No se pudo escribir el PDF ({e})"),
        ("That file name won't work.", "Ese nombre de archivo no sirve."),
        ("Folio can't write there", "Folio no puede escribir ahí"),
        ("That place is read-only", "Ese lugar es de solo lectura"),
        ("The disk is full", "El disco está lleno"),
        ("That folder is gone", "Esa carpeta ya no existe"),
        ("Couldn't write the file ({e})", "No se pudo escribir el archivo ({e})"),
        // Google Drive (experimental)
        ("Signed in as {who}", "Conectado como {who}"),
        ("Pick a PDF", "Elige un PDF"),
        ("Account", "Cuenta"),
        ("Switch account…", "Cambiar de cuenta…"),
        ("Disconnect", "Desconectar"),
        ("Loading your PDFs…", "Cargando tus PDFs…"),
        ("RECENT", "RECIENTES"),
        ("ALL · {n}", "TODOS · {n}"),
        ("Refresh", "Actualizar"),
        ("Drive disconnected", "Drive desconectado"),
        ("Saved", "Guardado"),
        ("Loading from Drive", "Cargando desde Drive"),
        ("Google Drive · {who}\nClick to browse", "Google Drive · {who}\nHaz clic para explorar"),
        ("Connecting to Drive…\nClick to cancel", "Conectando con Drive…\nHaz clic para cancelar"),
        ("Drive isn't connected\n{e}\nClick to connect", "Drive no está conectado\n{e}\nHaz clic para conectar"),
        ("Connect Google Drive", "Conectar Google Drive"),
        ("Google Drive isn't set up", "Google Drive no está configurado"),
        ("Drive isn't set up on this device.", "Drive no está configurado en este dispositivo."),
        ("No internet connection.", "Sin conexión a internet."),
        ("Sign-in took too long. Try again.", "El inicio de sesión tardó demasiado. Inténtalo de nuevo."),
        ("Sign-in was cancelled.", "Se canceló el inicio de sesión."),
        ("Couldn't sign in. Try again.", "No se pudo iniciar sesión. Inténtalo de nuevo."),
        ("Your session expired. Connect again.", "Tu sesión caducó. Vuelve a conectar."),
        ("Google didn't allow access to Drive.", "Google no permitió el acceso a Drive."),
        ("That file is no longer in your Drive.", "Ese archivo ya no está en tu Drive."),
        ("Drive is busy. Try again in a minute.", "Drive está ocupado. Inténtalo en un minuto."),
        ("Drive isn't responding. Try again later.", "Drive no responde. Inténtalo más tarde."),
        ("Couldn't save the file there.", "No se pudo guardar el archivo ahí."),
        ("Something went wrong with Drive. Try again.", "Algo falló con Drive. Inténtalo de nuevo."),
        ("No PDFs in your Drive.", "No hay PDF en tu Drive."),
        ("Sign in to Drive with", "Iniciar sesión en Drive con"),
        ("last used", "último usado"),
        ("Default browser", "Navegador predeterminado"),
        ("Copy link", "Copiar enlace"),
        ("Paste it in any browser to sign in", "Pégalo en cualquier navegador para iniciar sesión"),
        ("Link copied. Paste it in a browser.", "Enlace copiado. Pégalo en un navegador."),
        ("Finish signing in in your browser.", "Termina de iniciar sesión en tu navegador."),
        ("Scroll handle", "Barra de desplazamiento"),
        ("Add drive-credentials.json at {hint}", "Pon drive-credentials.json en {hint}"),
        ("Save to device…", "Guardar en el dispositivo…"),
        ("Book layout", "Modo libro"),
        ("Turn pages sideways, like a book", "Pasa las páginas de lado, como un libro"),
        ("Previous page", "Página anterior"),
        ("Next page", "Página siguiente"),
        // Continue reading
        ("Removed from Continue reading", "Quitado de Seguir leyendo"),
        ("Opening it again brings it back.", "Al abrirlo de nuevo vuelve a aparecer."),
        ("Remove from Continue reading", "Quitar de Seguir leyendo"),
        // Signing
        ("Sign…", "Firmar…"),
        ("Draw your signature on a page", "Dibuja tu firma en una página"),
        ("Drag a box on the page where your signature goes.", "Arrastra un recuadro en la página donde irá tu firma."),
        ("Drag a box where your signature goes.", "Arrastra un recuadro donde irá tu firma."),
        ("Remove it, or tap elsewhere to keep it.", "Quítala, o toca en otro sitio para conservarla."),
        ("Scroll to the page, then choose Place.", "Ve a la página y luego elige Colocar."),
        ("1 signature placed. Drag another box, or save.", "1 firma colocada. Arrastra otro recuadro, o guarda."),
        ("{n} signatures placed. Drag another box, or save.", "{n} firmas colocadas. Arrastra otro recuadro, o guarda."),
        ("Place", "Colocar"),
        ("Save signed copy", "Guardar copia firmada"),
        ("Remove signature", "Quitar firma"),
        ("Redraw signature", "Volver a dibujar la firma"),
        ("Done", "Listo"),
        ("Clear", "Borrar"),
        ("Ink colour", "Color de la tinta"),
        ("Draw your signature", "Dibuja tu firma"),
        ("Sign above the line", "Firma sobre la línea"),
        ("Couldn't save the signed copy", "No se pudo guardar la copia firmada"),
        ("Signed copy saved", "Copia firmada guardada"),
        ("Open the signed copy", "Abrir la copia firmada"),
        ("signed", "firmado"),
        // Organize by topic
        ("Organize by topic…", "Organizar por tema…"),
        ("Organize by topic?", "¿Organizar por temas?"),
        ("It reads titles, keywords and first pages, and suggests topics. A document can go in several. Nothing changes until you say so.", "Lee títulos, palabras clave y primeras páginas, y sugiere temas. Un documento puede ir en varios. Nada cambia hasta que lo digas."),
        ("Organize", "Organizar"),
        ("Not now", "Ahora no"),
        ("It's under Topics.", "Está en Temas."),
        ("Reading your documents…", "Leyendo tus documentos…"),
        ("{n} of {total}", "{n} de {total}"),
        ("No shared topics found", "No se encontraron temas en común"),
        ("Folio looks for subjects several documents have in common. Add more documents, or make topics yourself.", "Folio busca temas que varios documentos tengan en común. Añade más documentos o crea los temas tú."),
        ("OK", "Aceptar"),
        ("Suggested topics", "Temas sugeridos"),
        ("Untick any you don't want. A document can be in more than one topic.", "Desmarca los que no quieras. Un documento puede estar en más de un tema."),
        ("1 document", "1 documento"),
        ("{n} documents", "{n} documentos"),
        ("existing", "ya existe"),
        ("1 document sorted into 1 topic", "1 documento ordenado en 1 tema"),
        ("{d} documents sorted into 1 topic", "{d} documentos ordenados en 1 tema"),
        ("1 document sorted into {t} topics", "1 documento ordenado en {t} temas"),
        ("{d} documents sorted into {t} topics", "{d} documentos ordenados en {t} temas"),
        ("Rename or delete topics any time.", "Puedes renombrar o borrar los temas cuando quieras."),
        // Text box style
        ("Sans serif", "Sin serifa"),
        ("Serif", "Con serifa"),
        ("Monospaced", "Monoespaciada"),
        ("Bold", "Negrita"),
        ("Italic", "Cursiva"),
        ("Align left", "Alinear a la izquierda"),
        ("Centre", "Centrar"),
        ("Align right", "Alinear a la derecha"),
        ("Smaller", "Más pequeño"),
        ("Larger", "Más grande"),
        ("Fit to text", "Ajustar al texto"),
        ("Make the box as wide as its text again", "Vuelve a hacer el cuadro tan ancho como su texto"),
        ("{n} pt", "{n} pt"),
        // Search
        ("Title", "Título"),
        ("File", "Archivo"),
        ("Author", "Autor"),
        ("Keywords", "Palabras clave"),
        ("Subject", "Asunto"),
        ("Topic", "Tema"),
        ("Tag", "Etiqueta"),
        ("Text", "Texto"),
        // Updates
        ("Updates", "Actualizaciones"),
        ("This build of Folio doesn't check for updates.", "Esta versión de Folio no busca actualizaciones."),
        ("The update server didn't answer", "El servidor de actualizaciones no respondió"),
        ("Couldn't reach the update server. Are you online?", "No se pudo contactar el servidor de actualizaciones. ¿Hay conexión?"),
        ("This is a development build, so it isn't replaced.", "Es una versión de desarrollo, así que no se reemplaza."),
        ("There's no download for this system.", "No hay descarga para este sistema."),
        ("Folio can't update itself in {dir}. Download it from the release page.", "Folio no puede actualizarse en {dir}. Descárgalo desde la página de la versión."),
        ("Couldn't unpack the update.", "No se pudo descomprimir la actualización."),
        ("Couldn't update Folio", "No se pudo actualizar Folio"),
        ("You have {v}.", "Tienes la {v}."),
        ("Folio {v} is available", "Folio {v} está disponible"),
        ("Update now", "Actualizar ahora"),
        ("Download", "Descargar"),
        ("Later", "Más tarde"),
        ("Folio {v} is installed", "Folio {v} está instalado"),
        ("Restart Folio to use it. Otherwise it starts next time.", "Reinicia Folio para usarlo. Si no, se abrirá la próxima vez."),
        ("Restart now", "Reiniciar ahora"),
        ("Downloading the update…", "Descargando la actualización…"),
        ("Couldn't restart Folio", "No se pudo reiniciar Folio"),
        ("Performance mode", "Modo rendimiento"),
        ("Smaller text", "Letra más pequeña"),
        ("Bigger text", "Letra más grande"),
        ("No animations, for slower devices", "Sin animaciones, para equipos más lentos"),
        ("Close it and open it again.", "Ciérralo y vuelve a abrirlo."),
        ("Folio {v}", "Folio {v}"),
        ("Checking for updates…", "Buscando actualizaciones…"),
        ("Folio {v} is up to date", "Folio {v} está al día"),
        ("Installing Folio {v}…", "Instalando Folio {v}…"),
        ("Folio {v} is installed. Restart to use it.", "Folio {v} está instalado. Reinicia para usarlo."),
        ("Check now", "Buscar ahora"),
        ("Check for updates", "Buscar actualizaciones"),
        ("When Folio starts", "Al abrir Folio"),
        ("Install updates automatically", "Instalar actualizaciones automáticamente"),
        ("Download and install new versions without asking", "Descarga e instala las versiones nuevas sin preguntar"),
        ("On this system updates are installed by hand", "En este sistema las actualizaciones se instalan a mano"),
        ("Continue to Folio", "Continuar a Folio"),
        ("Downloading and putting it in place. Folio closes when it's done.", "Descargándola e instalándola. Folio se cerrará al terminar."),
        ("Folio is closing. Open it again to use the new version.", "Folio se está cerrando. Ábrelo de nuevo para usar la versión nueva."),
        ("Folio updates now and closes when it's done. Open it again to use the new version.", "Folio se actualiza ahora y se cierra al terminar. Ábrelo de nuevo para usar la versión nueva."),
        ("The download opens in your browser.", "La descarga se abre en tu navegador."),
        ("Update and close", "Actualizar y cerrar"),
        // Topics, the graph and organizing
        ("Collapse all", "Contraer todo"),
        ("Expand all", "Expandir todo"),
        ("Fold all", "Plegar todo"),
        ("Unfold all", "Desplegar todo"),
        ("Hide subtopics", "Ocultar subtemas"),
        ("Show subtopics", "Mostrar subtemas"),
        ("Inside “{name}”", "Dentro de “{name}”"),
        ("Its subtopic moves up a level.", "Su subtema sube un nivel."),
        ("Its subtopics move up a level.", "Sus subtemas suben un nivel."),
        ("Move into", "Mover a"),
        ("New subtopic", "Nuevo subtema"),
        ("New subtopic…", "Nuevo subtema…"),
        ("Sort by name", "Ordenar por nombre"),
        ("Sorted by name. Click to use your own order", "Ordenados por nombre. Haz clic para usar tu propio orden"),
        ("Subtopic name", "Nombre del subtema"),
        ("Topic graph", "Mapa de temas"),
        ("Top level", "Nivel superior"),
        ("1 subtopic", "1 subtema"),
        ("{n} subtopics", "{n} subtemas"),
        ("Filed in topic", "Archivado en el tema"),
        ("Fit to view", "Ajustar a la vista"),
        ("Hide documents", "Ocultar documentos"),
        ("Show documents", "Mostrar documentos"),
        ("Inside {path}", "Dentro de {path}"),
        ("Not in any topic", "En ningún tema"),
        ("Shares documents", "Comparte documentos"),
        ("Shares documents with {names}", "Comparte documentos con {names}"),
        ("Subtopic", "Subtema"),
        ("Topics and the documents they share appear here as a map.", "Aquí aparecen como un mapa los temas y los documentos que comparten."),
        ("Art and design", "Arte y diseño"),
        ("Astronomy", "Astronomía"),
        ("Authors", "Autores"),
        ("Biology", "Biología"),
        ("Books", "Libros"),
        ("Business", "Negocios"),
        ("Chemistry", "Química"),
        ("Computer science", "Informática"),
        ("Cooking", "Cocina"),
        ("{decade}s", "Años {decade}"),
        ("Decades", "Décadas"),
        ("Document types", "Tipos de documento"),
        ("Earth sciences", "Ciencias de la Tierra"),
        ("Economics", "Economía"),
        ("Education", "Educación"),
        ("Engineering", "Ingeniería"),
        ("English", "Inglés"),
        ("Finance", "Finanzas"),
        ("French", "Francés"),
        ("German", "Alemán"),
        ("Health and fitness", "Salud y ejercicio"),
        ("History", "Historia"),
        ("Invoices and receipts", "Facturas y recibos"),
        ("Italian", "Italiano"),
        ("Languages", "Idiomas"),
        ("Law", "Derecho"),
        ("Linguistics", "Lingüística"),
        ("Literature", "Literatura"),
        ("Machine learning", "Aprendizaje automático"),
        ("Mathematics", "Matemáticas"),
        ("Medicine", "Medicina"),
        ("Music", "Música"),
        ("Papers", "Artículos"),
        ("Philosophy", "Filosofía"),
        ("Physics", "Física"),
        ("Politics", "Política"),
        ("Portuguese", "Portugués"),
        ("Programming", "Programación"),
        ("Psychology", "Psicología"),
        ("Religion", "Religión"),
        ("Slides", "Diapositivas"),
        ("Sociology", "Sociología"),
        ("Spanish", "Español"),
        ("Statistics", "Estadística"),
        ("As arranged", "Como los ordenaste"),
        ("A to Z", "De la A a la Z"),
        ("Fully expanded", "Todo desplegado"),
        ("How a document's table of contents opens", "Cómo se abre el índice de un documento"),
        ("Topic order", "Orden de los temas"),
        ("Top level only", "Solo el primer nivel"),
        ("1 topic inside", "1 tema dentro"),
        ("{n} topics inside", "{n} temas dentro"),
        ("2 documents", "2 documentos"),
        ("3 documents", "3 documentos"),
        ("5 documents", "5 documentos"),
        ("All documents ({n})", "Todos los documentos ({n})"),
        ("Only unsorted ({n})", "Solo sin clasificar ({n})"),
        ("Arrangement", "Disposición"),
        ("Arranging topics inside each other", "Colocando unos temas dentro de otros"),
        ("Balanced", "Equilibrado"),
        ("Books, papers, slides, invoices and receipts", "Libros, artículos, diapositivas, facturas y recibos"),
        ("Broad fields", "Áreas amplias"),
        ("Change choices", "Cambiar opciones"),
        ("Checking the suggestions", "Revisando las sugerencias"),
        ("Choose how to group. Nothing changes until you confirm.", "Elige cómo agrupar. Nada cambia hasta que confirmes."),
        ("Dating documents", "Fechando los documentos"),
        ("Decade", "Década"),
        ("Document type", "Tipo de documento"),
        ("Field", "Área"),
        ("From titles, keywords, chapters and first pages", "De títulos, palabras clave, capítulos y primeras páginas"),
        ("Finding fields of study", "Buscando áreas de estudio"),
        ("Try other choices or a smaller minimum.", "Prueba otras opciones o un mínimo menor."),
        ("From copyright lines and file dates", "Según los avisos de copyright y las fechas de los archivos"),
        ("Group", "Grupo"),
        ("How detailed", "Nivel de detalle"),
        ("Folio suggests topics from your documents. You review them first.", "Folio sugiere temas según tus documentos. Los revisas antes."),
        ("Keep these topics", "Conservar estos temas"),
        ("Looking for subjects documents share", "Buscando materias que comparten los documentos"),
        ("Make topics from", "Crear temas según"),
        ("Matching authors", "Reconociendo autores"),
        ("Nest topics", "Anidar temas"),
        ("Subjects inside fields; other groups in their own topic", "Temas dentro de su campo; lo demás en su propio grupo"),
        ("{n} of {total} · {name}", "{n} de {total} · {name}"),
        ("You can undo it from the library.", "Puedes deshacerlo desde la biblioteca."),
        ("Undo it or try other choices.", "Deshazlo o prueba otras opciones."),
        ("Only when your library mixes languages", "Solo si tu biblioteca mezcla idiomas"),
        ("Organize by topic", "Organizar por temas"),
        ("Organizing your library", "Organizando tu biblioteca"),
        ("Authors with several documents", "Autores con varios documentos"),
        ("Reading titles, chapters and first pages", "Leyendo títulos, capítulos y primeras páginas"),
        ("Recognising languages", "Reconociendo idiomas"),
        ("Smallest topic", "Tema más pequeño"),
        ("Specific subjects", "Materias concretas"),
        ("Start", "Empezar"),
        ("Telling books, papers and slides apart", "Distinguiendo libros, artículos y diapositivas"),
        ("Nothing changes until you review.", "Nada cambia hasta que lo revises."),
        ("Topics put back as they were", "Temas restaurados como estaban"),
        ("Try again…", "Volver a intentar…"),
        ("Type", "Tipo"),
        ("Untick what you don't want. You can undo it later.", "Desmarca lo que no quieras. Se puede deshacer."),
        ("Which documents", "Qué documentos"),
        // Meaning in search, similar documents, cross references
        ("Found", "Encontrado"),
        ("Folio hasn't read this document yet, or it has no text.", "Folio aún no ha leído este documento, o no tiene texto."),
        ("Nothing in the library is much like it.", "Nada en la biblioteca se le parece mucho."),
        ("No similar documents", "No hay documentos parecidos"),
        ("Similar documents", "Documentos parecidos"),
        ("Documents about the same things, by what they say", "Documentos sobre lo mismo, por lo que dicen"),
        ("Like “{name}”", "Parecidos a “{name}”"),
        ("Publishers", "Editoriales"),
        ("Series", "Series"),
        ("Book", "Libro"),
        ("Paper", "Artículo"),
        ("Invoice or receipt", "Factura o recibo"),
        ("Also show in", "Mostrar también en"),
        ("Finding publishers and series", "Buscando editoriales y series"),
        ("Comparing documents with each other", "Comparando los documentos entre sí"),
        ("Publisher", "Editorial"),
        ("Read from the first pages", "Leída de las primeras páginas"),
        ("Multi-volume works and book series", "Obras en varios tomos y colecciones"),
        ("Place the rest by likeness", "Ubicar el resto por parecido"),
        ("Unplaced documents join the most similar topic", "Los documentos sin tema van al más parecido"),
        ("Also shown here. It lives at the top level.", "También se muestra aquí. Su lugar está en el nivel superior."),
        ("also here", "también aquí"),
        ("Hold Ctrl to show it in both places", "Mantén Ctrl para mostrarlo en ambos lugares"),
        ("Go to where it lives", "Ir a su lugar"),
        ("Only this reference goes. The topic and its documents stay.", "Solo se quita esta referencia. El tema y sus documentos se quedan."),
        ("Or drag it onto a topic and hold.", "O arrástralo sobre un tema y mantenlo ahí."),
        ("Or hold Ctrl while dropping it on a topic.", "O mantén Ctrl al soltarlo sobre un tema."),
        ("No other topics yet", "Aún no hay otros temas"),
        ("Also shown here. It lives in “{home}”.", "También se muestra aquí. Su lugar está en “{home}”."),
        ("Also show in “{target}”", "Mostrar también en “{target}”"),
        ("“{name}” is now inside “{target}”", "“{name}” ahora está dentro de “{target}”"),
        ("“{name}” can't also be inside “{target}”", "“{name}” no puede estar también dentro de “{target}”"),
        ("“{name}” is also in “{target}” now", "“{name}” ahora también está en “{target}”"),
        ("“{name}” is no longer shown in “{target}”", "“{name}” ya no se muestra en “{target}”"),
        ("Remove from “{host}”", "Quitar de “{host}”"),
        ("Also shown in", "También en"),
        ("its home", "su lugar"),
        ("Finish saving or signing first", "Termina de guardar o firmar primero"),
        ("Highlights not yet saved into the file", "Resaltados aún sin guardar en el archivo"),
        ("Close tab (Ctrl+W)", "Cerrar pestaña (Ctrl+W)"),
        ("“{name}” is no longer there", "“{name}” ya no está ahí"),
        ("Back to all documents", "Volver a todos los documentos"),
        // EPUB and DjVu books
        ("Documents", "Documentos"),
        ("Language", "Idioma"),
        ("This isn't an EPUB book Folio can read.", "Este no es un libro EPUB que Folio pueda leer."),
        ("This book has no pages Folio can show.", "Este libro no tiene páginas que Folio pueda mostrar."),
        ("This DjVu file has no pages.", "Este archivo DjVu no tiene páginas."),
        (
            "Only PDFs can hold highlights and signatures. Folio keeps this book's highlights itself.",
            "Solo los PDF pueden guardar resaltados y firmas. Folio guarda los resaltados de este libro por su cuenta.",
        ),
    ]
    .into_iter()
    .collect()
});

#[cfg(test)]
mod tests {
    use super::*;

    /// Every `tr("…")` and `trf!("…"` literal in the source has a Spanish entry.
    #[test]
    fn every_string_is_translated() {
        let mut missing = Vec::new();
        let mut stack = vec![std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/src"))];
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                    continue;
                }
                if p.extension().is_none_or(|x| x != "rs") || p.ends_with("i18n.rs") {
                    continue;
                }
                let src = std::fs::read_to_string(&p).unwrap();
                for open in ["tr(\"", "trf!(\"", "tip(\""] {
                    for (i, _) in src.match_indices(open) {
                        let rest = &src[i + open.len()..];
                        // `tr` must be a whole word (not `str("`, `attr("`).
                        if open == "tr(\"" && src[..i].chars().last().is_some_and(|c| c.is_alphanumeric() || c == '_') {
                            continue;
                        }
                        let Some(end) = rest.find('"') else { continue };
                        let key = rest[..end].replace("\\n", "\n");
                        if !ES.contains_key(key.as_str()) {
                            missing.push(format!("{}: {key:?}", p.file_name().unwrap().to_string_lossy()));
                        }
                    }
                }
            }
        }
        assert!(missing.is_empty(), "missing Spanish for:\n{}", missing.join("\n"));
    }

    #[test]
    fn fill_replaces_placeholders() {
        assert_eq!(fill("{a} of {b}", &[("a", &1), ("b", &"two")]), "1 of two");
    }
}
