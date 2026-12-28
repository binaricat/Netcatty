//! Fast-Path graphics and virtual-channel data can precede Font Map.
//! read_by_hint(X224) consumes unexpected Fast-Path PDUs, so read complete
//! frames during finalization and replay the interleaved traffic in order.
use super::*;
use bytes::BytesMut;
use ironrdp_connector::{credssp::CredsspSequence, Sequence};
use ironrdp_pdu::{rdp::headers::ShareDataPdu, Action};

type Packet = (Action, BytesMut);

// Match the shared queue in Electron's IronRDP connector while retaining
// the native per-connection byte budget for large early updates.
const MAX_DEFERRED_FRAMES: usize = 1024;
const MAX_DEFERRED_BYTES: usize = 16 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Pending {
    security: Option<ironrdp_pdu::crypto::standard_rdp::StandardRdpSecurity>,
    packets: std::collections::VecDeque<Packet>,
    bytes: usize,
}

impl Pending {
    pub(super) fn label(&self, protocol: u32) -> Option<&'static str> {
        use gcc::EncryptionMethod as Method;
        Some(match protocol {
            RDP_PROTO_STANDARD => match self.security.as_ref()?.info().encryption_method {
                Method::BIT_128 => "Standard RDP · RC4-128",
                Method::BIT_56 => "Standard RDP · RC4-56",
                Method::BIT_40 => "Standard RDP · RC4-40",
                Method::FIPS => "Standard RDP · FIPS",
                _ => return None,
            },
            RDP_PROTO_TLS => "TLS",
            RDP_PROTO_HYBRID_NLA | 8 => "TLS / NLA",
            4 => "RDSTLS",
            _ => return None,
        })
    }

    // Decrypt in wire order, before classifying or deferring packets. Replaying
    // a queued packet must not advance the stream cipher a second time.
    pub(super) fn decode(&mut self, packet: Packet) -> Result<Packet, TransportError> {
        let Some(security) = &mut self.security else {
            return Ok(packet);
        };
        let plain = security.decrypt_frame(&packet.1).map_err(session_error)?;
        Ok((packet.0, BytesMut::from(plain.as_slice())))
    }

    pub(super) async fn write(
        &mut self,
        writer: &mut impl FramedWrite,
        data: &[u8],
    ) -> Result<(), TransportError> {
        if let Some(security) = &mut self.security {
            let wire = security.encrypt_frames(data).map_err(session_error)?;
            writer.write_all(&wire).await?;
        } else {
            writer.write_all(data).await?;
        }
        Ok(())
    }

    pub(super) fn pop(&mut self) -> Option<Packet> {
        let packet = self.packets.pop_front()?;
        self.bytes -= packet.1.len();
        Some(packet)
    }

    pub(super) fn accept(
        &mut self,
        packet: Packet,
        channel: u16,
        finalizing: bool,
    ) -> Result<Option<BytesMut>, TransportError> {
        let defer = match packet.0 {
            Action::FastPath => true,
            Action::X224 => {
                ironrdp_pdu::mcs::decode_send_data_indication(&packet.1).is_ok_and(|m| {
                    m.channel_id != channel
                        || finalizing
                            && ironrdp_pdu::rdp::headers::decode_share_data(m).is_ok_and(|m| {
                                !matches!(
                                    m.pdu,
                                    ShareDataPdu::Synchronize(_)
                                        | ShareDataPdu::Control(_)
                                        | ShareDataPdu::FontMap(_)
                                        | ShareDataPdu::ServerSetErrorInfo(_)
                                        | ShareDataPdu::MonitorLayout(_)
                                )
                            })
                })
            }
        };
        if !defer {
            return Ok(Some(packet.1));
        }
        if self.packets.len() >= MAX_DEFERRED_FRAMES
            || self.bytes + packet.1.len() > MAX_DEFERRED_BYTES
        {
            return Err(session_error("Too much interleaved RDP activation data"));
        }
        self.bytes += packet.1.len();
        self.packets.push_back(packet);
        Ok(None)
    }
}

pub(super) async fn finish(
    _: ironrdp_tokio::Upgraded,
    mut connector: ClientConnector,
    framed: &mut Framed,
    hostname: &str,
    public_key: Vec<u8>,
) -> Result<(ConnectionOutcome, Pending), TransportError> {
    use connection::activation_error;
    let mut buf = ironrdp_core::WriteBuf::new();
    let mut pending = Pending::default();
    if let ClientConnectorState::Credssp {
        selected_protocol, ..
    } = connector.state
    {
        let (sequence, request) = CredsspSequence::init(
            connector.config.credentials.clone(),
            connector.config.domain.as_deref(),
            selected_protocol,
            hostname.into(),
            public_key,
            None,
        )
        .map_err(activation_error)?;
        ironrdp_tokio::perform_credssp(
            framed,
            &mut ReqwestNetworkClient::new(),
            &mut buf,
            sequence,
            request,
        )
        .await
        .map_err(activation_error)?;
        connector.mark_credssp_as_done();
    }
    loop {
        if let Some(outcome) = connector.state.take_outcome() {
            return Ok((outcome, pending));
        }
        buf.clear();
        if connector.config.enable_standard_rdp_security
            && matches!(
                connector.state,
                ClientConnectorState::SecureSettingsExchange { .. }
            )
        {
            pending.security = Some(
                connector
                    .start_standard_security(&mut buf)
                    .map_err(activation_error)?,
            );
            framed.write_all(buf.filled()).await?;
            buf.clear();
        }
        if connector.should_perform_multitransport() {
            // Same TCP-only policy as ironrdp_tokio::connect_finalize.
            let written = connector
                .complete_multitransport(
                    ironrdp_connector::MultitransportResult::Failure(
                        ironrdp_pdu::rdp::multitransport::MultitransportResponsePdu::E_ABORT,
                    ),
                    &mut buf,
                )
                .map_err(activation_error)?;
            if written.size().is_some() {
                pending.write(framed, buf.filled()).await?;
            }
            continue;
        }
        // Brokers can start RDPDR before Demand Active. The bootstrapping
        // message channel itself must still reach the connector.
        let phase = match &connector.state {
            ClientConnectorState::MultitransportBootstrapping { io_channel_id, .. } => {
                Some((*io_channel_id, false))
            }
            ClientConnectorState::CapabilitiesExchange {
                connection_activation,
            } => Some((connection_activation.io_channel_id(), false)),
            ClientConnectorState::ConnectionFinalization {
                connection_activation,
            } => Some((connection_activation.io_channel_id(), true)),
            _ => None,
        };
        let written = if let Some((channel, finalizing)) =
            phase.filter(|_| connector.next_pdu_hint().is_some())
        {
            let packet = pending.decode(framed.read_pdu().await?)?;
            let bytes = if matches!(packet.0, Action::X224)
                && ironrdp_pdu::mcs::decode_send_data_indication(&packet.1).is_ok_and(|m| {
                    m.channel_id != channel
                        && connector
                            .static_channels
                            .get_by_channel_id(m.channel_id)
                            .is_none()
                }) {
                packet.1
            } else if let Some(bytes) = pending.accept(packet, channel, finalizing)? {
                bytes
            } else {
                continue;
            };
            connector.step(&bytes, framed.last_read_at(), &mut buf)
        } else if pending.security.is_some() && connector.next_pdu_hint().is_some() {
            let (action, bytes) = pending.decode(framed.read_pdu().await?)?;
            if matches!(action, Action::FastPath) {
                pending.accept((action, bytes), 0, false)?;
                continue;
            }
            connector.step(&bytes, framed.last_read_at(), &mut buf)
        } else if pending.security.is_some() {
            connector.step_no_input(&mut buf)
        } else {
            let waiting_for_settings = matches!(connector.state, ClientConnectorState::BasicSettingsExchangeWaitResponse { .. });
            let step = ironrdp_tokio::single_sequence_step_read(framed, &mut connector, &mut buf).await;
            if let Err(error) = &step {
                if waiting_for_settings && std::error::Error::source(error)
                    .and_then(|source| source.downcast_ref::<std::io::Error>())
                    .is_some_and(|io| io.kind() == std::io::ErrorKind::UnexpectedEof)
                {
                    return Err(session_error("RDP server closed the connection during basic settings exchange (MCS Connect-Response)"));
                }
            }
            step
        }
        .map_err(activation_error)?;
        if written.size().is_some() {
            pending.write(framed, buf.filled()).await?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn mixed_wire_packets_survive_font_map_and_preserve_leftover() {
        use ironrdp_pdu::{mcs::SendDataIndication, x224::X224};
        let channel = ironrdp_core::encode_vec(&X224(SendDataIndication {
            initiator_id: 1001,
            channel_id: 1004,
            user_data: std::borrow::Cow::Borrowed(b"channel"),
        }))
        .unwrap();
        let fast = [0x00, 0x05, 0x03, 0x00, 0x00];
        let mut buf = ironrdp_core::WriteBuf::new();
        ironrdp_pdu::rdp::headers::encode_share_data(
            1001,
            1003,
            1,
            ShareDataPdu::FontMap(Default::default()),
            &mut buf,
        )
        .unwrap();
        let mut font = buf.filled().to_vec();
        // The share encoder emits an MCS request. Model the server indication.
        assert_eq!(font[7], 0x64);
        font[7] = 0x68;
        // A fragmented desktop refresh interleaved with virtual channel
        // traffic can fill the shared 1024-frame queue before Font Map.
        let mut initial = [channel.as_slice(), &fast, &channel].repeat(341);
        initial.push(&fast);
        let wire = [initial.concat(), font, fast.to_vec()].concat();
        let mut framed = TokioFramed::new(wire.as_slice());
        let mut pending = Pending::default();
        loop {
            let packet = framed.read_pdu().await.unwrap();
            if let Some(control) = pending.accept(packet, 1003, true).unwrap() {
                assert!(is_late_font_map(&control, 1003));
                break;
            }
        }
        for expected in initial {
            let (action, packet) = pending.pop().unwrap();
            assert_eq!(action, Action::from_fp_output_header(expected[0]).unwrap());
            assert_eq!(packet.as_ref(), expected);
        }
        assert!(pending.pop().is_none());
        assert_eq!(framed.read_pdu().await.unwrap().1.as_ref(), fast);
    }

    #[test]
    fn early_updates_are_bounded_and_replayed_in_wire_order() {
        let mut pending = Pending::default();
        for n in 0..1024u16 {
            assert!(pending
                .accept(
                    (Action::FastPath, BytesMut::from(n.to_le_bytes().as_slice())),
                    1003,
                    true
                )
                .unwrap()
                .is_none());
        }
        assert!(pending
            .accept((Action::FastPath, BytesMut::new()), 1003, true)
            .is_err());
        for n in 0..1024u16 {
            assert_eq!(pending.pop().unwrap().1.as_ref(), n.to_le_bytes());
        }
        assert_eq!(pending.bytes, 0);
        assert!(pending.pop().is_none());
    }

    #[test]
    fn large_early_frames_still_obey_the_byte_budget_until_drained() {
        let mut pending = Pending::default();
        let packet = || (Action::FastPath, BytesMut::zeroed(24 * 1024));
        for _ in 0..MAX_DEFERRED_BYTES / (24 * 1024) {
            assert!(pending.accept(packet(), 1003, true).unwrap().is_none());
        }
        assert!(pending.accept(packet(), 1003, true).is_err());
        pending.pop().unwrap();
        assert!(pending.accept(packet(), 1003, true).unwrap().is_none());
    }
}
