// NOVA_OS - core/src/ipc/endpoint.rs
//
// سجل نقاط الاتصال وطوابير الرسائل واستدعاءات sys_send / sys_receive.

use crate::caps::{CapTable, Handle, ObjectId, Rights};
use super::message::Message;
use alloc::collections::VecDeque;
use alloc::vec::Vec;

/// نقطة اتصال واحدة (Endpoint): طابور FIFO للرسائل.
pub struct Endpoint {
    queue: VecDeque<Message>,
}

impl Endpoint {
    fn new() -> Self {
        Endpoint {
            queue: VecDeque::new(),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum IpcError {
    /// المقبض لا يحمل الحق المطلوب (SEND أو RECEIVE)
    PermissionDenied,
    /// الكائن المستهدف غير موجود في السجل.
    NoSuchEndpoint,
    /// الـ Endpoint فارغ حاليًا.
    Empty,
}

/// سجل كل نقاط الاتصال الحقيقية في النظام.
pub struct EndpointRegistry {
    endpoints: Vec<Option<Endpoint>>,
}

impl EndpointRegistry {
    pub fn new() -> Self {
        EndpointRegistry {
            endpoints: Vec::new(),
        }
    }

    pub fn create_endpoint(&mut self) -> ObjectId {
        for (i, slot) in self.endpoints.iter_mut().enumerate() {
            if slot.is_none() {
                *slot = Some(Endpoint::new());
                return ObjectId(i as u64);
            }
        }
        self.endpoints.push(Some(Endpoint::new()));
        ObjectId((self.endpoints.len() - 1) as u64)
    }

    pub fn send_raw(&mut self, object: ObjectId, msg: Message) -> Result<(), IpcError> {
        match self.endpoints.get_mut(object.0 as usize) {
            Some(Some(ep)) => {
                ep.queue.push_back(msg);
                Ok(())
            }
            _ => Err(IpcError::NoSuchEndpoint),
        }
    }

    fn receive_raw(&mut self, object: ObjectId) -> Result<Message, IpcError> {
        match self.endpoints.get_mut(object.0 as usize) {
            Some(Some(ep)) => ep.queue.pop_front().ok_or(IpcError::Empty),
            _ => Err(IpcError::NoSuchEndpoint),
        }
    }
}

/// استدعاء نظام الإرسال: يتحقق من Rights::SEND ويحقن ختم الـ Capability عتادياً.
pub fn sys_send(
    cap_table: &CapTable,
    registry: &mut EndpointRegistry,
    handle: Handle,
    mut msg: Message,
) -> Result<ObjectId, IpcError> {
    let cap = cap_table
        .check_with_cap(handle, Rights::SEND)
        .map_err(|_| IpcError::PermissionDenied)?;
    msg.badge = cap.badge();
    registry.send_raw(cap.object(), msg)?;
    Ok(cap.object())
}

/// استدعاء نظام الاستقبال: يتحقق من Rights::RECEIVE أولاً.
pub fn sys_receive(
    cap_table: &CapTable,
    registry: &mut EndpointRegistry,
    handle: Handle,
) -> Result<Message, IpcError> {
    let object = cap_table
        .check(handle, Rights::RECEIVE)
        .map_err(|_| IpcError::PermissionDenied)?;
    registry.receive_raw(object)
}

/// يتحقق من صحة مقبض الاستقبال ويُرجع ObjectId الخاص به.
pub fn check_receive_handle(
    cap_table: &CapTable,
    handle: Handle,
) -> Result<ObjectId, IpcError> {
    cap_table
        .check(handle, Rights::RECEIVE)
        .map_err(|_| IpcError::PermissionDenied)
}

/// السجل الوحيد لكل نقاط الاتصال في النظام.
pub static mut ENDPOINT_REGISTRY: Option<EndpointRegistry> = None;

/// يُهيّئ السجل العام مرة واحدة فقط عند الإقلاع.
pub unsafe fn init_registry() {
    ENDPOINT_REGISTRY = Some(EndpointRegistry::new());
}
