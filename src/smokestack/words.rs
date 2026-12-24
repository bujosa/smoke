//! The texts a Smokestack app shows. One table, so a missing translation cannot compile.

/// Key, English, Spanish.
const WORDS: &[(&str, &str, &str)] = &[
    ("lang", "en", "es"),
    // Accounts
    (
        "signed_out",
        "Sign in again to continue",
        "Vuelve a entrar para continuar",
    ),
    (
        "only_admin",
        "Only an administrator can do this",
        "Solo un administrador puede hacer esto",
    ),
    (
        "setup_done",
        "This app already has an administrator",
        "Esta aplicación ya tiene un administrador",
    ),
    (
        "sign_in_failed",
        "The email or password is not correct",
        "El correo o la contraseña no son correctos",
    ),
    (
        "password_short",
        "Use at least 10 characters for the password",
        "Usa al menos 10 caracteres en la contraseña",
    ),
    (
        "password_long",
        "Use at most 200 characters for the password",
        "Usa como máximo 200 caracteres en la contraseña",
    ),
    ("name_missing", "Enter a name", "Escribe un nombre"),
    (
        "email_invalid",
        "Enter a valid email",
        "Escribe un correo válido",
    ),
    (
        "email_taken",
        "Another account already uses this email",
        "Otra cuenta ya usa este correo",
    ),
    ("role_invalid", "Choose a role", "Elige un rol"),
    (
        "current_wrong",
        "The current password is not correct",
        "La contraseña actual no es correcta",
    ),
    (
        "last_admin",
        "The app needs at least one administrator",
        "La aplicación necesita al menos un administrador",
    ),
    (
        "first_account",
        "Create the first account",
        "Crea la primera cuenta",
    ),
    (
        "first_account_help",
        "This account manages the team and can add more people.",
        "Esta cuenta administra el equipo y puede añadir a más personas.",
    ),
    ("sign_in_to", "Sign in to $app$", "Entra en $app$"),
    ("create_account", "Create account", "Crear cuenta"),
    ("sign_in", "Sign in", "Entrar"),
    ("sign_out", "Sign out", "Salir"),
    ("one_moment", "One moment…", "Un momento…"),
    ("name", "Name", "Nombre"),
    ("email", "Email", "Correo"),
    ("password", "Password", "Contraseña"),
    (
        "password_help",
        "At least 10 characters",
        "Al menos 10 caracteres",
    ),
    (
        "password_share",
        "At least 10 characters. Share it privately and ask them to change it.",
        "Al menos 10 caracteres. Compártela en privado y pide que la cambie.",
    ),
    (
        "password_keep",
        "Leave it empty to keep the current one. A new one signs them out everywhere.",
        "Déjala vacía para mantener la actual. Una nueva cierra todas sus sesiones.",
    ),
    ("current_password", "Current password", "Contraseña actual"),
    ("new_password", "New password", "Contraseña nueva"),
    ("change_password", "Change password", "Cambiar contraseña"),
    (
        "password_changed",
        "Password changed. Other devices were signed out.",
        "Contraseña cambiada. Se cerraron las demás sesiones.",
    ),
    ("team", "Team", "Equipo"),
    ("account", "Your account", "Tu cuenta"),
    ("add_person", "Add person", "Añadir persona"),
    ("role", "Role", "Rol"),
    (
        "role_help",
        "Administrators also manage the team.",
        "Los administradores también gestionan el equipo.",
    ),
    ("admin", "Administrator", "Administrador"),
    ("member", "Member", "Miembro"),
    ("remove", "Remove", "Quitar"),
    (
        "remove_person",
        "Remove this person?",
        "¿Quitar a esta persona?",
    ),
    (
        "remove_person_help",
        "They lose access at once. The records they created stay.",
        "Pierde el acceso de inmediato. Los registros que creó se mantienen.",
    ),
    // Pages
    ("menu", "Menu", "Menú"),
    ("close_menu", "Close menu", "Cerrar menú"),
    ("add", "New {}", "Añadir {}"),
    ("all", "All", "Todos"),
    ("search", "Search by {}", "Buscar por {}"),
    ("empty", "There are no {} yet.", "Todavía no hay {}."),
    (
        "no_match",
        "Nothing matches this search.",
        "Nada coincide con esta búsqueda.",
    ),
    ("try_again", "Try again", "Reintentar"),
    ("previous", "Previous", "Anterior"),
    ("next", "Next", "Siguiente"),
    ("range", "of", "de"),
    ("yes", "Yes", "Sí"),
    ("no", "No", "No"),
    ("choose", "Choose…", "Elegir…"),
    ("none", "None", "Ninguno"),
    ("find_option", "Search {}", "Buscar en {}"),
    ("save", "Save", "Guardar"),
    ("saving", "Saving…", "Guardando…"),
    ("saved", "Saved", "Guardado"),
    ("cancel", "Cancel", "Cancelar"),
    ("back", "Back", "Volver"),
    ("delete", "Delete", "Eliminar"),
    ("deleted", "Deleted", "Eliminado"),
    (
        "delete_title",
        "Delete this record?",
        "¿Eliminar este registro?",
    ),
    (
        "delete_help",
        "This cannot be undone.",
        "Esta acción no se puede deshacer.",
    ),
    (
        "latest",
        "Showing the latest 10",
        "Se muestran los 10 más recientes",
    ),
    // Checks
    (
        "not_found",
        "This record does not exist",
        "Este registro no existe",
    ),
    (
        "field_missing",
        "Enter a value for {}",
        "Completa el campo {}",
    ),
    (
        "field_choose",
        "Choose a value for {}",
        "Elige un valor para {}",
    ),
    (
        "field_number",
        "Enter a number for {}",
        "Escribe un número en {}",
    ),
    (
        "field_integer",
        "Enter a whole number for {}",
        "Escribe un número entero en {}",
    ),
    (
        "field_rule",
        "The value of {} is not allowed",
        "El valor de {} no está permitido",
    ),
    (
        "in_use",
        "This record is still in use in {}",
        "Este registro todavía se usa en {}",
    ),
    (
        "field_taken",
        "Another record already uses this value for {}",
        "Otro registro ya usa este valor en {}",
    ),
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    Es,
}

pub fn get(lang: Lang, key: &str) -> &'static str {
    let (_, en, es) = WORDS
        .iter()
        .find(|(k, _, _)| *k == key)
        .unwrap_or_else(|| panic!("smokestack: unknown text '{key}'"));
    match lang {
        Lang::En => en,
        Lang::Es => es,
    }
}

/// `dueDate`, `due_date` and `DueDate` read "Due date".
pub fn human(name: &str) -> String {
    let mut out = String::new();
    let mut lower_before = false;
    for c in name.chars() {
        if c == '_' {
            out.push(' ');
            lower_before = false;
            continue;
        }
        if c.is_uppercase() && lower_before {
            out.push(' ');
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
        lower_before = c.is_lowercase() || c.is_ascii_digit();
    }
    let mut chars = out.trim().chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => out,
    }
}

/// For the middle of a sentence. Acronyms keep their capitals.
pub fn lower_first(text: &str) -> String {
    let mut chars = text.chars();
    match (chars.next(), chars.clone().next()) {
        (Some(first), Some(second)) if second.is_uppercase() => {
            format!("{first}{}", chars.as_str())
        }
        (Some(first), _) => first.to_lowercase().chain(chars).collect(),
        _ => String::new(),
    }
}

/// Plural of the last word of a name. Any app can set its own `title`.
pub fn plural(lang: Lang, word: &str) -> String {
    let lower = word.to_lowercase();
    let vowel = |c: Option<char>| matches!(c, Some('a' | 'e' | 'i' | 'o' | 'u'));
    let last = lower.chars().last();
    let before = lower.chars().rev().nth(1);
    let cut = |n: usize| -> String {
        let keep = word.chars().count().saturating_sub(n);
        word.chars().take(keep).collect()
    };
    match lang {
        Lang::Es if last == Some('z') => format!("{}ces", cut(1)),
        Lang::Es if vowel(last) || matches!(last, Some('á' | 'é' | 'ó')) => format!("{word}s"),
        Lang::Es if last == Some('s') => word.to_string(),
        Lang::Es => format!("{word}es"),
        Lang::En if last == Some('y') && !vowel(before) => format!("{}ies", cut(1)),
        Lang::En
            if matches!(last, Some('s' | 'x' | 'z'))
                || lower.ends_with("ch")
                || lower.ends_with("sh") =>
        {
            format!("{word}es")
        }
        Lang::En => format!("{word}s"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_become_text() {
        assert_eq!(human("due_date"), "Due date");
        assert_eq!(human("InProgress"), "In progress");
        assert_eq!(human("sku"), "Sku");
        assert_eq!(human("SKU"), "SKU");
        assert_eq!(lower_first("Job order"), "job order");
        assert_eq!(lower_first("SKU"), "SKU");
    }

    #[test]
    fn plurals_follow_the_language() {
        for (one, many) in [
            ("Job", "Jobs"),
            ("Category", "Categories"),
            ("Box", "Boxes"),
            ("Day", "Days"),
        ] {
            assert_eq!(plural(Lang::En, one), many);
        }
        for (one, many) in [
            ("Cliente", "Clientes"),
            ("Orden", "Ordenes"),
            ("Luz", "Luces"),
        ] {
            assert_eq!(plural(Lang::Es, one), many);
        }
    }
}
