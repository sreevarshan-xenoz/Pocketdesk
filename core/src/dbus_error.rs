//! What a D-Bus call was answered with, when it was refused.

use ashpd::zbus::{Error, fdo};

/// The D-Bus name of the error a call was answered with, or `None` when no
/// answer came (no bus, a connection lost). zbus gives an error the bus
/// itself defines, such as `ServiceUnknown`, as [`Error::FDO`] and any
/// other as [`Error::MethodError`]: a match on one of them misses the rest.
pub fn answered(error: &Error) -> Option<String> {
    use ashpd::zbus::DBusError as _;
    match error {
        Error::MethodError(name, _, _) => Some(name.to_string()),
        Error::FDO(error) => match &**error {
            fdo::Error::ZBus(inner) => answered(inner),
            error => Some(error.name().to_string()),
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_of_the_buss_own_is_named_as_one_of_a_services() {
        let gone = Error::from(fdo::Error::ServiceUnknown("no such name".into()));
        assert_eq!(
            answered(&gone).as_deref(),
            Some("org.freedesktop.DBus.Error.ServiceUnknown")
        );
        let wrapped = Error::from(fdo::Error::ZBus(gone));
        assert_eq!(
            answered(&wrapped).as_deref(),
            Some("org.freedesktop.DBus.Error.ServiceUnknown")
        );
    }

    #[test]
    fn a_call_with_no_answer_has_no_name() {
        assert_eq!(answered(&Error::Failure("lost".into())), None);
        let lost = Error::from(std::io::Error::other("lost"));
        assert_eq!(answered(&lost), None);
        assert_eq!(answered(&Error::from(fdo::Error::ZBus(lost))), None);
    }
}
