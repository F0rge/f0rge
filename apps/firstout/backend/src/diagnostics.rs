//! Allowlisted fields for error logs. Error messages and sources can contain request data.

use std::{borrow::Cow, error::Error};

use diesel::result::{DatabaseErrorKind as Kind, Error as Diesel};

use crate::application::ports::ImageFailure;

pub(crate) fn internal_failure_class(mut cause: &(dyn Error + 'static)) -> Cow<'static, str> {
    for _ in 0..8 {
        if let Some(error) = cause.downcast_ref::<Diesel>() {
            return database_failure_class(error).into();
        }
        // Its two fields are fixed names, never text from the picture.
        if let Some(error) = cause.downcast_ref::<ImageFailure>() {
            return error.to_string().into();
        }
        let Some(source) = cause.source() else {
            break;
        };
        cause = source;
    }
    "internal".into()
}

pub(crate) fn database_failure_class(error: &Diesel) -> &'static str {
    match error {
        Diesel::DatabaseError(kind, _) => match kind {
            Kind::UniqueViolation => "database_unique_violation",
            Kind::ForeignKeyViolation => "database_foreign_key_violation",
            Kind::CheckViolation => "database_check_violation",
            Kind::NotNullViolation => "database_not_null_violation",
            Kind::ExclusionViolation => "database_exclusion_violation",
            Kind::RestrictViolation => "database_restrict_violation",
            Kind::SerializationFailure => "database_serialization_failure",
            Kind::ReadOnlyTransaction => "database_read_only_transaction",
            Kind::UnableToSendCommand => "database_command_send_failure",
            Kind::ClosedConnection => "database_closed_connection",
            _ => "database_query_failure",
        },
        Diesel::RollbackErrorOnCommit { .. } | Diesel::BrokenTransactionManager => {
            "database_transaction_failure"
        }
        Diesel::NotFound => "database_row_not_found",
        _ => "database_driver_failure",
    }
}
