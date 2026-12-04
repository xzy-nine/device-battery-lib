//! Implements the different HID++ wireless receivers.
//!
//! Because of the lack of public documentation about the different receivers
//! and their capabilities, and because I currently only own a single Bolt
//! receiver, this module is largely incomplete. I would be more than happy for
//! anyone who owns a different receiver, with Unifying having the highest
//! priority, and who is willing to actively support its implementation by
//! providing information and testing.
//!
//! Receivers can generally only be differentiated by their USB vendor and
//! product IDs, so [`detect`] dispatches through the shared
//! `openlogi-device-registry`.

use std::sync::Arc;

use openlogi_device_registry::receiver::{ReceiverProtocol, find_receiver};
use thiserror::Error;

use crate::{
    channel::{HidppChannel, MessageListenerGuard},
    emitter::EventEmitter,
    protocol::v10::{self, Hidpp10Error},
};

pub mod bolt;
pub mod unifying;

/// The index to use when communicating with the receiver on any HID++ channel.
pub const RECEIVER_DEVICE_INDEX: u8 = 0xff;

/// Tries to detect the receiver present on a HID++ channel.
pub fn detect(chan: Arc<HidppChannel>) -> Option<Receiver> {
    match find_receiver(chan.vendor_id, chan.product_id)?.protocol {
        ReceiverProtocol::Bolt => bolt::Receiver::new(chan).ok().map(Receiver::Bolt),
        ReceiverProtocol::Unifying => unifying::Receiver::new(chan).ok().map(Receiver::Unifying),
    }
}

/// Represents a HID++ wireless receiver.
#[derive(Clone)]
#[non_exhaustive]
pub enum Receiver {
    /// Logi Bolt receiver.
    Bolt(bolt::Receiver),
    /// Logitech Unifying receiver.
    Unifying(unifying::Receiver),
}

impl Receiver {
    /// Provides a human-readable name for the receiver.
    #[must_use]
    pub fn name(&self) -> String {
        match self {
            Self::Bolt(_) => "Logi Bolt Receiver",
            Self::Unifying(_) => "Unifying Receiver",
        }
        .to_string()
    }

    /// Provides a string that uniquely identifies the specific receiver.
    ///
    /// This MAY be the serial number, but it may also be any other value that
    /// is defined as unique.
    pub async fn get_unique_id(&self) -> Result<String, ReceiverError> {
        match self {
            Self::Bolt(bolt) => bolt.get_unique_id().await,
            Self::Unifying(unifying) => unifying.get_unique_id().await,
        }
    }
}

/// 按协议校验通道后，装配一台接收器的监听器与事件发射器。
///
/// Bolt 与 Unifying 的 `Receiver::new` 除协议枚举与事件解码函数外完全相同：
/// 校验 VID/PID 归属、建立事件发射器、登记受保护的报文监听器、组装结构体。
/// 差异由 `protocol` 与 `decode` 两个参数承载，装配流程只此一份。
///
/// `decode` 只在报文不是某个请求的响应时调用：已匹配的报文是响应而非通知。
///
/// # Errors
///
/// 通道的 VID/PID 不属于 `protocol` 对应的接收器时返回
/// [`ReceiverError::UnknownReceiver`]。
pub(crate) fn assemble_receiver<E, D>(
    chan: Arc<HidppChannel>,
    protocol: ReceiverProtocol,
    decode: D,
) -> Result<(Arc<EventEmitter<E>>, Arc<MessageListenerGuard>), ReceiverError>
where
    E: Clone + Send + Sync + 'static,
    D: Fn(&v10::Message) -> Option<E> + Send + Sync + 'static,
{
    if find_receiver(chan.vendor_id, chan.product_id).is_none_or(|r| r.protocol != protocol) {
        return Err(ReceiverError::UnknownReceiver);
    }

    let emitter = Arc::new(EventEmitter::new());

    let listener = chan.add_msg_listener_guarded({
        let emitter = Arc::clone(&emitter);
        move |raw, matched| {
            // 已匹配到某个请求的报文是响应，不是通知。
            if matched {
                return;
            }
            if let Some(event) = decode(&v10::Message::from(raw)) {
                emitter.emit(event);
            }
        }
    });

    Ok((emitter, Arc::new(listener)))
}

/// Represents an error returned by a receiver.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum ReceiverError {
    /// Indicates that no supported receiver could be identified on a HID++
    /// channel.
    #[error("no (supported) receiver could be found")]
    UnknownReceiver,

    /// Indicates that a HID++1.0 register access resulted in an error.
    #[error("a HID++1.0 error occurred")]
    Protocol(#[from] Hidpp10Error),
}
