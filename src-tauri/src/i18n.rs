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
        ("Want Folio to organize your documents by topic?", "¿Quieres que Folio organice tus documentos por tema?"),
        ("It reads titles, keywords and first pages, and suggests topics. A document can go in several. Nothing changes until you say so.", "Lee títulos, palabras clave y primeras páginas, y sugiere temas. Un documento puede ir en varios. Nada cambia hasta que lo digas."),
        ("Organize", "Organizar"),
        ("Not now", "Ahora no"),
        ("You'll find it under Topics whenever you want it.", "Lo encontrarás en Temas cuando lo quieras."),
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
