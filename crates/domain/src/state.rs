use crate::{DomainError, Order, OrderStatus};

pub fn can_transition(from: OrderStatus, to: OrderStatus) -> bool {
    if from == to {
        return true;
    }
    match from {
        OrderStatus::Created => matches!(
            to,
            OrderStatus::Sent | OrderStatus::Rejected | OrderStatus::Cancelled
        ),
        OrderStatus::Sent => matches!(
            to,
            OrderStatus::Accepted
                | OrderStatus::PartiallyFilled
                | OrderStatus::Filled
                | OrderStatus::Rejected
                | OrderStatus::Cancelled
                | OrderStatus::Unknown
        ),
        OrderStatus::Accepted => matches!(
            to,
            OrderStatus::PartiallyFilled
                | OrderStatus::Filled
                | OrderStatus::Rejected
                | OrderStatus::Cancelled
                | OrderStatus::Unknown
        ),
        OrderStatus::PartiallyFilled => matches!(
            to,
            OrderStatus::PartiallyFilled
                | OrderStatus::Filled
                | OrderStatus::Cancelled
                | OrderStatus::Unknown
        ),
        OrderStatus::Unknown => matches!(
            to,
            OrderStatus::Accepted
                | OrderStatus::PartiallyFilled
                | OrderStatus::Filled
                | OrderStatus::Rejected
                | OrderStatus::Cancelled
        ),
        OrderStatus::Filled | OrderStatus::Rejected | OrderStatus::Cancelled => false,
    }
}

impl Order {
    pub fn transition(
        &mut self,
        next: OrderStatus,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Result<(), DomainError> {
        if !can_transition(self.status, next) {
            return Err(DomainError::InvalidStateTransition {
                from: self.status.to_string(),
                to: next.to_string(),
            });
        }
        self.status = next;
        self.updated_at = now;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_order_lifecycle_transitions() {
        assert!(can_transition(OrderStatus::Created, OrderStatus::Sent));
        assert!(can_transition(OrderStatus::Sent, OrderStatus::Accepted));
        assert!(can_transition(
            OrderStatus::Accepted,
            OrderStatus::PartiallyFilled
        ));
        assert!(can_transition(
            OrderStatus::PartiallyFilled,
            OrderStatus::Filled
        ));
        assert!(can_transition(OrderStatus::Sent, OrderStatus::Unknown));
        assert!(can_transition(OrderStatus::Unknown, OrderStatus::Filled));
    }

    #[test]
    fn terminal_states_reject_further_transitions() {
        assert!(!can_transition(OrderStatus::Filled, OrderStatus::Cancelled));
        assert!(!can_transition(
            OrderStatus::Rejected,
            OrderStatus::Accepted
        ));
        assert!(!can_transition(OrderStatus::Cancelled, OrderStatus::Filled));
    }
}
