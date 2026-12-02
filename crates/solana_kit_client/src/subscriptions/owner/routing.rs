//! Incoming JSON-RPC frame routing, acknowledgement settlement, and early-notification buffering.

use super::{Connection, Early, Error, Failure, NotificationKind, Payload, PendingFailure, Phase};

enum DeliveryTarget {
    None,
    Single(u32),
    Multiple,
}

impl Connection {
    pub(super) fn receive(&mut self, body: &[u8]) -> Result<(), Failure> {
        let frame = crate::validate::parse_ws_frame(body, self.budget.frame)?;

        match frame {
            crate::validate::WsFrame::Ack {
                id,
                jsonrpc,
                result,
                error,
            } => self.ack(id, &jsonrpc, result, error),
            crate::validate::WsFrame::Notification {
                jsonrpc,
                method,
                subscription,
                result,
            } => self.notification(&jsonrpc, &method, subscription, result),
        }
    }

    fn find_pending_request(&self, id: u32) -> Option<u32> {
        self.physical
            .iter()
            .find_map(|(key, entry)| match entry.phase {
                Phase::Subscribing { request, .. } | Phase::Unsubscribing { request, .. }
                    if request == id =>
                {
                    Some(*key)
                }
                _ => None,
            })
    }

    fn ack(
        &mut self,
        id: u32,
        jsonrpc: &str,
        result: Option<&str>,
        error: Option<&str>,
    ) -> Result<(), Failure> {
        let key = self.find_pending_request(id).ok_or(Failure::Correlation)?;

        if jsonrpc != "2.0" {
            return Err(Failure::Protocol(Error::Envelope));
        }

        match (result, error) {
            (Some(raw), None) => self.accept(key, raw)?,
            (None, Some(err_raw)) => {
                let remote = crate::validate::decode::decode_remote_error(err_raw)?;
                self.remote_error(key, remote)?;
            }
            _ => return Err(Failure::Protocol(Error::Envelope)),
        }

        self.discard_early_if_settled();
        Ok(())
    }

    fn accept(&mut self, key: u32, raw: &str) -> Result<(), Failure> {
        let entry = self.physical.get(&key).ok_or(Failure::Closed)?;

        if matches!(entry.phase, Phase::Unsubscribing { .. }) {
            return self.accept_unsubscribe(key, raw);
        }

        let server = crate::validate::decode::decode_u64(raw)?;

        if self
            .physical
            .values()
            .any(|entry| entry.server() == Some(server))
        {
            return Err(Failure::Correlation);
        }

        self.physical.get_mut(&key).ok_or(Failure::Closed)?.phase = Phase::Active(server);
        self.route_early(key, server)
    }

    fn accept_unsubscribe(&mut self, key: u32, raw: &str) -> Result<(), Failure> {
        let accepted = crate::validate::decode::decode_bool(raw)?;
        let entry = self.physical.get_mut(&key).ok_or(Failure::Closed)?;
        let quarantine = !accepted && entry.sharing.is_some();

        entry.reserved_server = if quarantine {
            entry.phase.server()
        } else {
            None
        };

        entry.phase = Phase::Ended;
        entry.quarantined = quarantine;
        self.end_unsubscribe_entries(key, accepted);
        Ok(())
    }

    fn end_unsubscribe_entries(&mut self, key: u32, accepted: bool) {
        for entry in self
            .entries
            .values_mut()
            .filter(|entry| entry.physical == key && !entry.ended)
        {
            entry.ended = true;

            if !accepted {
                entry.failure = Some(PendingFailure::Local(Failure::UnsubscribeFalse));
            }
        }
    }

    fn route_early(&mut self, key: u32, server: u64) -> Result<(), Failure> {
        let buffered = std::mem::take(&mut self.early);

        for early in buffered {
            if early.server != server {
                self.early.push_back(early);

                continue;
            }

            self.release(early.method.len() + early.result.len());
            self.route(key, &early.method, &early.result)?;
        }

        Ok(())
    }

    // Unknown server IDs are retained only while subscribe replies can identify them.
    fn notification(
        &mut self,
        jsonrpc: &str,
        method: &str,
        subscription: u64,
        result: &str,
    ) -> Result<(), Failure> {
        if jsonrpc != "2.0" {
            return Err(Failure::Protocol(Error::Envelope));
        }

        let key = self
            .physical
            .iter()
            .find_map(|(key, entry)| (entry.server() == Some(subscription)).then_some(*key));

        if let Some(key) = key {
            return self.route(key, method, result);
        }

        if self
            .physical
            .values()
            .any(|entry| matches!(entry.phase, Phase::Subscribing { .. }))
        {
            self.retain(result.len() + method.len())?;
            self.early.push_back(Early {
                server: subscription,
                method: method.to_owned(),
                result: Box::from(result),
            });
        }

        Ok(())
    }

    fn delivery_target(&self, physical: u32) -> DeliveryTarget {
        let mut iter = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.physical == physical && super::sharing::receives(entry))
            .map(|(&entry_key, _)| entry_key);

        let Some(first) = iter.next() else {
            return DeliveryTarget::None;
        };

        if iter.next().is_some() {
            DeliveryTarget::Multiple
        } else {
            DeliveryTarget::Single(first)
        }
    }

    fn route(&mut self, key: u32, method: &str, raw: &str) -> Result<(), Failure> {
        let entry = self.physical.get(&key).ok_or(Failure::Closed)?;

        if entry.notification != method || entry.kind != NotificationKind::Json {
            return Err(Failure::Method);
        }

        match self.delivery_target(key) {
            DeliveryTarget::None => Ok(()),
            DeliveryTarget::Single(single_key) => {
                self.deliver_json(core::slice::from_ref(&single_key), raw)
            }
            DeliveryTarget::Multiple => {
                let keys = self.receivers(key);
                self.deliver_json(&keys, raw)
            }
        }
    }

    fn deliver_json(&mut self, keys: &[u32], raw: &str) -> Result<(), Failure> {
        let bytes = raw.len();
        self.preflight(keys, bytes)?;

        for &key in keys {
            let entry = self.entries.get_mut(&key).ok_or(Failure::Closed)?;
            entry.bytes += bytes;
            entry.queue.push_back(Payload::Json(Box::from(raw)));
        }

        Ok(())
    }

    pub(super) fn discard_early_if_settled(&mut self) {
        if self
            .physical
            .values()
            .any(|entry| matches!(entry.phase, Phase::Subscribing { .. }))
        {
            return;
        }

        let early = std::mem::take(&mut self.early);

        for frame in early {
            self.release(frame.result.len() + frame.method.len());
        }
    }
}
