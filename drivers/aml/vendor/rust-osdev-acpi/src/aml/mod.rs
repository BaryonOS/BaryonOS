mod match_expr;

pub mod namespace;
pub mod object;
pub mod op_region;

use crate::Lock;
use crate::{Handle, Handler};
use alloc::{
    string::{String, ToString},
    sync::Arc,
    vec,
    vec::Vec,
};
use bit_field::BitField;
use core::{
    mem,
    str::{self, FromStr},
    sync::atomic::{AtomicU64, Ordering},
};
use match_expr::{MatchOp, do_match};
use namespace::{AmlName, Namespace, NamespaceLevelKind};
use object::{
    FieldFlags, FieldUnit, FieldUnitKind, FieldUpdateRule, MethodFlags, Object, ObjectToken, ObjectType,
    ReferenceKind, WrappedObject,
};
use op_region::{OpRegion, RegionSpace};

/// Helper macro to extract an expected set of [`Argument`]s from the given [`OpInFlight`]. Use
/// like:
/// ``` ignore,rust
/// extract_args!(op => [Argument::Object(source), Argument::Object(target)]);
/// extract_args!(op[0..2] => [Argument::Object(source), Argument::Namespace(name)]);
/// ```
macro_rules! extract_args {
    ($op:ident => $args:tt) => {
        let $args = &$op.arguments[..] else {
            return Err(AmlError::InternalError(alloc::format!(
                "Operation has invalid argument types: {}, in {}:{}",
                stringify!($args),
                file!(),
                line!(),
            )));
        };
    };
    ($op:ident[$x:expr] => $args:tt) => {
        let $args = &$op.arguments[$x] else {
            return Err(AmlError::InternalError(alloc::format!(
                "Operation has invalid argument types: {}, in {}:{}",
                stringify!($args),
                file!(),
                line!(),
            )));
        };
    };
}

/// A virtual machine for AML. It loads tables and keeps the namespace and all objects.
pub struct Interpreter<H: Handler> {
    pub handler: H,
    pub namespace: Lock<Namespace>,
    object_token: Lock<ObjectToken>,
    integer_size: IntegerSize,
    next_mutex: AtomicU64,
}

const GLOBAL_LOCK: Handle = Handle(0);

/// The largest buffer or string, in bytes, and the largest package, in elements.
pub const MAX_OBJECT: usize = 64 * 1024;
/// A package can hold the same package many times, so the whole of a copy has a limit too.
const MAX_COPY: usize = 1024 * 1024;
const MAX_COPY_DEPTH: usize = 32;
/// How deep scopes and devices can lie inside each other.
pub const MAX_NAME_DEPTH: usize = 64;
pub const MAX_ELEMENTS: usize = 4096;

/// The value returned by the `Revision` opcode.
const INTERPRETER_REVISION: u64 = 1;

/// The maximum number of times a name used as a package element may resolve to another such name
/// before we give up. Real firmware doesn't chain these at all, but broken tables must not be able
/// to make us loop forever.
const MAX_NAME_PATH_INDIRECTIONS: usize = 8;

// The following constants are public as they are referenced from the AmlError docs.
/// How many nested method calls are allowed. They use the heap, not the stack.
pub const MAX_STACK_DEPTH: usize = 256;

impl<H: Handler> Interpreter<H> {
    pub fn new(handler: H, dsdt_revision: u8) -> Self {
        Interpreter {
            handler,
            namespace: Lock::new(Namespace::new(GLOBAL_LOCK)),
            object_token: Lock::new(unsafe { ObjectToken::create_interpreter_token() }),
            integer_size: IntegerSize::from_revision(dsdt_revision),
            next_mutex: AtomicU64::new(1),
        }
    }

    /// An integer as wide as the tables use them.
    fn int(&self, value: u64) -> u64 {
        match self.integer_size {
            IntegerSize::FourBytes => value & 0xffff_ffff,
            IntegerSize::EightBytes => value,
        }
    }

    fn native_result(&self, result: WrappedObject) -> Result<WrappedObject, AmlError> {
        let integer = match &*result.try_read()? {
            Object::Integer(value) => Some(*value),
            _ => None,
        };
        Ok(if let Some(value) = integer { Object::Integer(self.int(value)).wrap() } else { result })
    }
    /// "True" and `Ones`.
    fn truth(&self, value: bool) -> Object {
        Object::Integer(if value { self.int(u64::MAX) } else { 0 })
    }

    /// Load the supplied byte stream as an AML table. This should be only the encoded AML stream -
    /// not the header at the start of a table.
    ///
    /// A statement that fails, for example because it asks for an access that the host refuses, is
    /// skipped as a whole, and the rest of the table is still loaded. Returns how many were.
    pub fn load_table(&self, stream: &[u8]) -> Result<u32, AmlError> {
        let mut context = MethodContext::new_from_table(stream);
        let mut above = Vec::new();
        let mut skipped = 0;
        loop {
            match self.run(&mut context, &mut above) {
                Ok(_) => return Ok(skipped),
                Err(
                    error @ (AmlError::BorrowConflict
                    | AmlError::TooMuch(_)
                    | AmlError::MethodStackExceeded
                    | AmlError::Malformed
                    | AmlError::InternalError(_)
                    | AmlError::IllegalOpcode(_)
                    | AmlError::RunOutOfStream),
                ) => {
                    self.give_up(&context, &above, 1);
                    return Err(error);
                }
                Err(error) => {
                    trace!("Skipping a statement: {:?}", error);
                    // The table itself is at the bottom; methods that it called are given up.
                    if !above.is_empty() {
                        self.give_up(&context, &above, 1);
                        context = above.swap_remove(0);
                        above.clear();
                    }
                    context.skip_statement()?;
                    skipped += 1;
                }
            }
        }
    }

    /// Evaluate an object at the given path in the namespace. If the object is a method, this
    /// invokes the method with the given set of arguments.
    pub fn evaluate(&self, path: AmlName, args: Vec<WrappedObject>) -> Result<WrappedObject, AmlError> {
        trace!("Invoking AML method: {}", path);
        self.handler.step()?;

        let object = self.namespace.lock().get(path.clone())?.clone();
        let (scope, native) = match &*object.try_read()? {
            Object::Method { scope, .. } => (Some(scope.clone()), None),
            Object::NativeMethod { f, .. } => (None, Some(f.clone())),
            _ => (None, None),
        };
        if let Some(scope) = scope {
            let context = MethodContext::new_from_method(object, args, scope.clone())?;
            self.namespace.lock().enter_method(scope)?;
            self.do_execute_method(context)
        } else if let Some(native) = native {
            self.native_result(native(&args)?)
        } else {
            Ok(object)
        }
    }

    pub fn evaluate_if_present(
        &self,
        path: AmlName,
        args: Vec<WrappedObject>,
    ) -> Result<Option<WrappedObject>, AmlError> {
        match self.evaluate(path.clone(), args) {
            Ok(result) => Ok(Some(result)),
            Err(AmlError::ObjectDoesNotExist(not_present)) => {
                if path == not_present {
                    Ok(None)
                } else {
                    Err(AmlError::ObjectDoesNotExist(not_present))
                }
            }
            Err(other) => Err(other),
        }
    }

    fn do_execute_method(&self, mut context: MethodContext) -> Result<WrappedObject, AmlError> {
        let mut above = Vec::new();
        let result = self.run(&mut context, &mut above);
        if result.is_err() {
            self.give_up(&context, &above, 0);
        }
        result
    }

    fn run(
        &self,
        context: &mut MethodContext,
        context_stack: &mut Vec<MethodContext>,
    ) -> Result<WrappedObject, AmlError> {
        /*
         * This is the main loop that executes operations. Every op is handled at the top-level of
         * the loop to prevent pathological stack growth from nested operations.
         *
         * The loop has three main stages:
         *   1) Check if any in-flight operations are ready to be executed (i.e. have collected all
         *      their arguments). An operation completing may contribute the last required argument
         *      of the one above, so this is repeated for as many operations as are ready to be
         *      retired.
         *   2) Look at the next opcode in the stream. If we've run out of opcodes in the current
         *      block, run logic to determine where in the stream we should move to next. Special
         *      logic at this level handles things like moving in/out of package definitions, and
         *      performing control flow.
         *   3) When the next opcode is determined, use it to interpret the next portion of the
         *      stream. If that is data, the correct number of bytes can be consumed and
         *      contributed to the current in-flight operation. If it's an opcode, a new in-flight
         *      operation is started, and we go round the loop again.
         *
         * This scheme is what allows the interpreter to use a loop that somewhat resembles a
         * traditional fast bytecode VM, but also provides enough flexibility to handle the
         * quirkier parts of the AML grammar, particularly the left-to-right encoding of operands.
         */
        loop {
            self.handler.step()?;

            /*
             * First, see if we've gathered enough arguments to complete some in-flight operations.
             */
            while let Some(op) = context.in_flight.pop_if(|op| op.arguments.len() == op.expected_arguments) {
                self.handler.step()?;
                match op.op {
                    Opcode::Add
                    | Opcode::Subtract
                    | Opcode::Multiply
                    | Opcode::ShiftLeft
                    | Opcode::ShiftRight
                    | Opcode::Mod
                    | Opcode::Nand
                    | Opcode::And
                    | Opcode::Or
                    | Opcode::Nor
                    | Opcode::Xor => self.do_binary_maths(context, op)?,
                    Opcode::Divide => self.do_divide(context, op)?,
                    Opcode::Not | Opcode::FindSetLeftBit | Opcode::FindSetRightBit => {
                        self.do_unary_maths(context, op)?;
                    }
                    Opcode::Increment | Opcode::Decrement => {
                        extract_args!(op => [Argument::Object(target)]);
                        let operand = target.clone().unwrap_reference()?;
                        let field = match &*operand.try_read()? {
                            Object::FieldUnit(field) => Some(field.clone()),
                            _ => None,
                        };
                        let value = if let Some(field) = field {
                            self.do_field_read(&field)?.try_read()?.to_integer_implicit(self.integer_size)?
                        } else {
                            operand.try_read()?.to_integer_implicit(self.integer_size)?
                        };
                        let new_value = self.int(if op.op == Opcode::Increment {
                            value.wrapping_add(1)
                        } else {
                            value.wrapping_sub(1)
                        });
                        let result = self.do_store(target.clone(), Object::Integer(new_value).wrap())?;
                        context.contribute_arg(Argument::Object(result));
                        context.retire_op(op);
                    }
                    Opcode::LAnd
                    | Opcode::LOr
                    | Opcode::LNot
                    | Opcode::LNotEqual
                    | Opcode::LLessEqual
                    | Opcode::LGreaterEqual
                    | Opcode::LEqual
                    | Opcode::LGreater
                    | Opcode::LLess => self.do_logical_op(context, op)?,
                    Opcode::ToBuffer => self.do_to_buffer(context, op)?,
                    Opcode::ToInteger => self.do_to_integer(context, op)?,
                    Opcode::ToString => self.do_to_string(context, op)?,
                    Opcode::ToDecimalString | Opcode::ToHexString => self.do_to_dec_hex_string(context, op)?,
                    Opcode::Mid => self.do_mid(context, op)?,
                    Opcode::Concat => self.do_concat(context, op)?,
                    Opcode::ConcatRes => {
                        extract_args!(op => [
                            Argument::Object(source1),
                            Argument::Object(source2),
                            Argument::Object(target)
                        ]);
                        let source1 = source1.clone().unwrap_transparent_reference()?;
                        let source2 = source2.clone().unwrap_transparent_reference()?;
                        let source1_guard = source1.try_read()?;
                        let source1 = source1_guard.as_buffer()?;
                        let source2_guard = source2.try_read()?;
                        let source2 = source2_guard.as_buffer()?;
                        let result = {
                            // Validate descriptor boundaries, not descriptor-specific payload semantics.
                            fn strip_end_tag(buf: &[u8]) -> Result<&[u8], AmlError> {
                                object_size(buf.len())?;
                                if buf.is_empty() {
                                    return Ok(buf);
                                }
                                let mut at = 0usize;
                                while at < buf.len() {
                                    let tag = buf[at];
                                    let size = if tag & 0x80 == 0 {
                                        usize::from(tag & 7) + 1
                                    } else {
                                        let header_end = at.checked_add(3).ok_or(AmlError::Malformed)?;
                                        if header_end > buf.len() {
                                            return Err(AmlError::Malformed);
                                        }
                                        usize::from(u16::from_le_bytes([buf[at + 1], buf[at + 2]]))
                                            .checked_add(3)
                                            .ok_or(AmlError::Malformed)?
                                    };
                                    let end = at.checked_add(size).ok_or(AmlError::Malformed)?;
                                    if end > buf.len() {
                                        return Err(AmlError::Malformed);
                                    }
                                    if tag == 0x79 {
                                        if end != buf.len() {
                                            return Err(AmlError::Malformed);
                                        }
                                        if buf[at + 1] != 0
                                            && buf.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte)) != 0
                                        {
                                            return Err(AmlError::Malformed);
                                        }
                                        return Ok(&buf[..at]);
                                    }
                                    at = end;
                                }
                                Err(AmlError::Malformed)
                            }
                            let (first, second) = (strip_end_tag(source1)?, strip_end_tag(source2)?);
                            object_size(
                                first
                                    .len()
                                    .checked_add(second.len())
                                    .and_then(|length| length.checked_add(2))
                                    .ok_or(AmlError::TooMuch(Limit::Size))?,
                            )?;
                            let mut buffer = Vec::from(first);
                            buffer.extend_from_slice(second);
                            // Add a new end-tag
                            buffer.push(0x79);
                            // Don't calculate the new real checksum - just use 0
                            buffer.push(0x00);
                            Object::Buffer(buffer).wrap()
                        };
                        drop(source1_guard);
                        drop(source2_guard);
                        // TODO: use potentially-updated result for return value here
                        self.do_store(target.clone(), result.clone())?;
                        context.contribute_arg(Argument::Object(result));
                        context.retire_op(op);
                    }
                    Opcode::Reset => {
                        extract_args!(op => [Argument::Object(sync_object)]);
                        let sync_object = sync_object.clone().unwrap_reference()?;

                        if let Object::Event(ref counter) = *sync_object.try_read()? {
                            counter.store(0, Ordering::Release);
                        } else {
                            return Err(AmlError::InvalidOperationOnObject {
                                op: Operation::ResetEvent,
                                typ: sync_object.try_read()?.typ(),
                            });
                        }
                    }
                    Opcode::Signal => {
                        extract_args!(op => [Argument::Object(sync_object)]);
                        let sync_object = sync_object.clone().unwrap_reference()?;

                        if let Object::Event(ref counter) = *sync_object.try_read()? {
                            counter.fetch_add(1, Ordering::AcqRel);
                        } else {
                            return Err(AmlError::InvalidOperationOnObject {
                                op: Operation::SignalEvent,
                                typ: sync_object.try_read()?.typ(),
                            });
                        }
                    }
                    Opcode::Wait => {
                        extract_args!(op => [Argument::Object(sync_object), Argument::Object(timeout)]);
                        let sync_object = sync_object.clone().unwrap_reference()?;
                        let timeout = timeout.clone().unwrap_transparent_reference()?.as_integer()?;

                        let counter = match &*sync_object.try_read()? {
                            Object::Event(counter) => counter.clone(),
                            other => {
                                return Err(AmlError::InvalidOperationOnObject {
                                    op: Operation::WaitEvent,
                                    typ: other.typ(),
                                });
                            }
                        };
                        {
                            let mut signalled = counter.load(Ordering::Acquire) > 0;
                            if !signalled {
                                // The bounded host adapter has no authority for an indefinite wait.
                                if timeout >= 0xffff {
                                    return Err(AmlError::TooMuch(Limit::Sleep));
                                }
                                self.handler.sleep(timeout)?;
                                signalled = counter.load(Ordering::Acquire) > 0;
                            }
                            if signalled {
                                counter.fetch_sub(1, Ordering::AcqRel);
                            }
                            context.contribute_arg(Argument::Object(self.truth(!signalled).wrap()));
                        }
                    }
                    Opcode::Notify => {
                        // TODO: support notify handlers (ACPICA without one ignores it too)
                        extract_args!(op => [Argument::Object(object), Argument::Object(value)]);
                        let value = value.clone().unwrap_transparent_reference()?.as_integer()?;
                        trace!("Ignoring Notify of {} with value {}", object, value);
                        context.retire_op(op);
                    }
                    Opcode::FromBCD => self.do_from_bcd(context, op)?,
                    Opcode::ToBCD => self.do_to_bcd(context, op)?,
                    Opcode::Name => {
                        extract_args!(op => [Argument::Namestring(name), Argument::Object(object)]);
                        let name = name.resolve(&context.current_scope)?;
                        self.namespace.lock().insert(name, object.clone())?;
                        context.retire_op(op);
                    }
                    Opcode::Fatal => {
                        extract_args!(op => [Argument::ByteData(typ), Argument::DWordData(code), Argument::Object(arg)]);
                        let _ = (typ, code, arg);
                        return Err(AmlError::FatalErrorEncountered);
                    }
                    Opcode::OpRegion => {
                        extract_args!(op => [
                            Argument::Namestring(name),
                            Argument::ByteData(region_space),
                            Argument::Object(region_offset),
                            Argument::Object(region_length),
                        ]);
                        let region_offset = region_offset.clone().unwrap_transparent_reference()?;
                        let region_length = region_length.clone().unwrap_transparent_reference()?;

                        let region = Object::OpRegion(OpRegion::new(
                            RegionSpace::from(*region_space),
                            region_offset.as_integer()?,
                            region_length.as_integer()?,
                        ));
                        self.namespace.lock().insert(name.resolve(&context.current_scope)?, region.wrap())?;
                        context.retire_op(op);
                    }
                    Opcode::DataRegion => {
                        extract_args!(op => [
                            Argument::Namestring(name),
                            Argument::Object(signature),
                            Argument::Object(oem_id),
                            Argument::Object(oem_table_id),
                        ]);
                        let _ = (signature, oem_id, oem_table_id);

                        // Not supported: a region that the host refuses, so that the table still loads.
                        let region = Object::OpRegion(OpRegion::new(RegionSpace::Oem(0xff), 0, 0));
                        self.namespace.lock().insert(name.resolve(&context.current_scope)?, region.wrap())?;
                        context.retire_op(op);
                    }
                    Opcode::Buffer => {
                        extract_args!(op => [
                            Argument::TrackedPc(start_pc),
                            Argument::PkgLength(pkg_length),
                            Argument::Object(buffer_size),
                        ]);
                        let buffer_size =
                            buffer_size.clone().unwrap_transparent_reference()?.as_integer()? as usize;

                        let buffer_len = context.remaining(*start_pc, *pkg_length)?;
                        let mut buffer = vec![0; object_size(buffer_size.max(buffer_len))?];
                        buffer[..buffer_len].copy_from_slice(
                            &context.current_block.stream()
                                [context.current_block.pc..(context.current_block.pc + buffer_len)],
                        );
                        context.current_block.pc += buffer_len;

                        context.contribute_arg(Argument::Object(Object::Buffer(buffer).wrap()));
                        context.retire_op(op);
                    }
                    Opcode::Package => {
                        let mut elements = Vec::with_capacity(op.expected_arguments);
                        for arg in &op.arguments {
                            let Argument::Object(object) = arg else {
                                return Err(AmlError::InternalError(
                                    "Invalid argument type produced for package element".to_string(),
                                ));
                            };
                            elements.push(object.clone());
                        }

                        /*
                         * We can end up completing a package's in-flight op in two circumstances:
                         *    - If the correct number of elements are supplied, we end up here
                         *      first, and then later in the block's finishing logic.
                         *    - If less elements are supplied, we end up in the block's finishing
                         *      logic to add some `Uninitialized`s, then go round again to complete
                         *      the in-flight operation.
                         *
                         * To make these consistent, we always remove the block here, making sure
                         * we've finished it as a sanity check.
                         */
                        // Elements beyond the stated number are ignored.
                        if context.current_block.kind != BlockKind::Package {
                            return Err(AmlError::Malformed);
                        }
                        context.leave_block()?;
                        context.contribute_arg(Argument::Object(Object::Package(elements).wrap()));
                        context.retire_op(op);
                    }
                    Opcode::VarPackage => {
                        extract_args!(op[0..1] => [Argument::Object(total_elements)]);
                        let total_elements =
                            total_elements.clone().unwrap_transparent_reference()?.as_integer()? as usize;

                        let mut elements = Vec::with_capacity(package_size(total_elements)?);
                        for arg in op.arguments[1..].iter().take(total_elements) {
                            let Argument::Object(object) = arg else {
                                return Err(AmlError::InternalError(
                                    "Invalid argument type produced for package element".to_string(),
                                ));
                            };
                            elements.push(object.clone());
                        }

                        /*
                         * As above, we always remove the block here after the in-flight op has
                         * been retired.
                         */
                        // Elements beyond the stated number are ignored.
                        if context.current_block.kind != BlockKind::VarPackage {
                            return Err(AmlError::Malformed);
                        }
                        context.leave_block()?;
                        context.contribute_arg(Argument::Object(Object::Package(elements).wrap()));
                        context.retire_op(op);
                    }
                    Opcode::If => {
                        extract_args!(op => [
                            Argument::TrackedPc(start_pc),
                            Argument::PkgLength(then_length),
                            Argument::Object(predicate),
                        ]);
                        let predicate = predicate.clone().unwrap_transparent_reference()?.as_integer()?;
                        let remaining_then_length = context.remaining(*start_pc, *then_length)?;

                        if predicate > 0 {
                            context.start_new_block(BlockKind::IfThenBranch, remaining_then_length)?;
                        } else {
                            context.current_block.pc += remaining_then_length;

                            /*
                             * Skip over the prolog to the else branch if present. Also handle if
                             * there are no more bytes to peek - the `If` op could be the last op
                             * in a block.
                             */
                            const DEF_ELSE_OP: u8 = 0xa1;
                            match context.peek() {
                                Ok(DEF_ELSE_OP) => {
                                    context.next()?;
                                    let _else_length = context.pkglength()?;
                                }
                                Ok(_) => (),
                                Err(AmlError::RunOutOfStream) => (),
                                Err(other) => Err(other)?,
                            }
                        }
                        context.retire_op(op);
                    }
                    opcode @ Opcode::CreateBitField
                    | opcode @ Opcode::CreateByteField
                    | opcode @ Opcode::CreateWordField
                    | opcode @ Opcode::CreateDWordField
                    | opcode @ Opcode::CreateQWordField => {
                        extract_args!(op => [Argument::Object(buffer), Argument::Object(index)]);
                        let name = context.namestring()?;
                        let index = index.clone().unwrap_transparent_reference()?.as_integer()?;
                        let (offset, length) = match opcode {
                            Opcode::CreateBitField => (index, 1),
                            Opcode::CreateByteField => {
                                (index.checked_mul(8).ok_or(AmlError::IndexOutOfBounds)?, 8)
                            }
                            Opcode::CreateWordField => {
                                (index.checked_mul(8).ok_or(AmlError::IndexOutOfBounds)?, 16)
                            }
                            Opcode::CreateDWordField => {
                                (index.checked_mul(8).ok_or(AmlError::IndexOutOfBounds)?, 32)
                            }
                            Opcode::CreateQWordField => {
                                (index.checked_mul(8).ok_or(AmlError::IndexOutOfBounds)?, 64)
                            }
                            _ => return Err(AmlError::Malformed),
                        };
                        self.namespace.lock().insert(
                            name.resolve(&context.current_scope)?,
                            Object::BufferField { buffer: buffer.clone(), offset: offset as usize, length }.wrap(),
                        )?;
                        context.retire_op(op);
                    }
                    Opcode::CreateField => {
                        extract_args!(op => [Argument::Object(buffer), Argument::Object(bit_index), Argument::Object(num_bits)]);
                        let name = context.namestring()?;
                        let bit_index = bit_index.clone().unwrap_transparent_reference()?.as_integer()?;
                        let num_bits = num_bits.clone().unwrap_transparent_reference()?.as_integer()?;

                        self.namespace.lock().insert(
                            name.resolve(&context.current_scope)?,
                            Object::BufferField {
                                buffer: buffer.clone(),
                                offset: bit_index as usize,
                                length: num_bits as usize,
                            }
                            .wrap(),
                        )?;
                        context.retire_op(op);
                    }
                    Opcode::CopyObject => {
                        extract_args!(op => [Argument::Object(object), Argument::Object(target)]);
                        let result = self.do_copy_object(target.clone(), object.clone())?;
                        context.contribute_arg(Argument::Object(result));
                        context.retire_op(op);
                    }
                    Opcode::Store => {
                        extract_args!(op => [Argument::Object(object), Argument::Object(target)]);
                        let result = self.do_store(target.clone(), object.clone())?;
                        context.contribute_arg(Argument::Object(result));
                        context.retire_op(op);
                    }
                    Opcode::RefOf => {
                        extract_args!(op => [Argument::Object(object)]);
                        let reference =
                            Object::Reference { kind: ReferenceKind::RefOf, inner: object.clone() }.wrap();
                        context.contribute_arg(Argument::Object(reference));
                        context.retire_op(op);
                    }
                    Opcode::CondRefOf => {
                        extract_args!(op => [Argument::Object(object), Argument::Object(target)]);
                        let unresolved = matches!(
                            &*object.try_read()?,
                            Object::Reference { kind: ReferenceKind::Unresolved, .. }
                        );
                        let result = if unresolved {
                            Object::Integer(0)
                        } else {
                            let reference =
                                Object::Reference { kind: ReferenceKind::RefOf, inner: object.clone() }.wrap();
                            self.do_store(target.clone(), reference)?;
                            self.truth(true)
                        };
                        context.contribute_arg(Argument::Object(result.wrap()));
                        context.retire_op(op);
                    }
                    Opcode::DerefOf => {
                        extract_args!(op => [Argument::Object(object)]);
                        let result = self.do_deref_of(object.clone(), &context.current_scope)?;
                        context.contribute_arg(Argument::Object(result));
                        context.retire_op(op);
                    }
                    Opcode::Load => {
                        extract_args!(op => [Argument::Namestring(object), Argument::Object(result)]);
                        // TODO: read the AML from the object and load it
                        trace!("Ignoring unsupported DefLoad operation (object={}, result = {})", object, result);
                        context.retire_op(op);
                        return Err(AmlError::LibUnimplemented);
                    }
                    Opcode::LoadTable => {
                        extract_args!(op => [
                            Argument::Object(signature),
                            Argument::Object(oem_id),
                            Argument::Object(oem_table_id),
                            Argument::Object(root_path),
                            Argument::Object(parameter_path),
                            Argument::Object(parameter_data),
                        ]);
                        // TODO: search for the table in the RSDT/XSDT and load the contained AML
                        trace!(
                            "Ignoring unsupported DefLoadTable operation (signature = {}, oem_id = {}, oem_table_id = {}, root_path = {}, parameter_path = {}, parameter_data = {})",
                            signature, oem_id, oem_table_id, root_path, parameter_path, parameter_data
                        );
                        context.retire_op(op);
                        return Err(AmlError::LibUnimplemented);
                    }
                    Opcode::Sleep => {
                        extract_args!(op => [Argument::Object(msec)]);
                        self.handler.sleep(msec.clone().unwrap_transparent_reference()?.as_integer()?)?;
                        context.retire_op(op);
                    }
                    Opcode::Stall => {
                        extract_args!(op => [Argument::Object(usec)]);
                        self.handler.stall(usec.clone().unwrap_transparent_reference()?.as_integer()?)?;
                        context.retire_op(op);
                    }
                    Opcode::Acquire => {
                        extract_args!(op => [Argument::Object(mutex)]);
                        let mutex = mutex.clone().unwrap_reference()?;
                        let mutex = match &*mutex.try_read()? {
                            Object::Mutex { mutex, .. } => *mutex,
                            other => {
                                return Err(AmlError::InvalidOperationOnObject {
                                    op: Operation::Acquire,
                                    typ: other.typ(),
                                });
                            }
                        };
                        let _timeout = context.next_u16()?;

                        // One thread and reentrant mutexes: only the lock shared with the firmware counts.
                        if mutex == GLOBAL_LOCK {
                            self.handler.lock_firmware(true)?;
                        }
                        // Zero: acquired. Without this the operation that asked would wait for ever.
                        context.contribute_arg(Argument::Object(Object::Integer(0).wrap()));

                        context.retire_op(op);
                    }
                    Opcode::Release => {
                        extract_args!(op => [Argument::Object(mutex)]);
                        let mutex = mutex.clone().unwrap_reference()?;
                        let mutex = match &*mutex.try_read()? {
                            Object::Mutex { mutex, .. } => *mutex,
                            other => {
                                return Err(AmlError::InvalidOperationOnObject {
                                    op: Operation::Release,
                                    typ: other.typ(),
                                });
                            }
                        };

                        if mutex == GLOBAL_LOCK {
                            self.handler.lock_firmware(false)?;
                        }

                        context.retire_op(op);
                    }
                    Opcode::InternalMethodCall => {
                        if context_stack.len() >= MAX_STACK_DEPTH {
                            return Err(AmlError::MethodStackExceeded);
                        }

                        extract_args!(op[0..2] => [Argument::Object(method), Argument::Namestring(_method_scope)]);
                        let args = op.arguments[2..]
                            .iter()
                            .map(|arg| {
                                if let Argument::Object(arg) = arg {
                                    Ok(arg.clone())
                                } else {
                                    Err(AmlError::Malformed)
                                }
                            })
                            .collect::<Result<Vec<_>, _>>()?;

                        let (scope, native) = match &*method.try_read()? {
                            Object::Method { scope, .. } => (Some(scope.clone()), None),
                            Object::NativeMethod { f, .. } => (None, Some(f.clone())),
                            _ => return Err(AmlError::Malformed),
                        };
                        if let Some(scope) = scope {
                            let new_context = MethodContext::new_from_method(method.clone(), args, scope.clone())?;
                            self.namespace.lock().enter_method(scope)?;
                            let old_context = mem::replace(context, new_context);
                            context_stack.push(old_context);
                            context.retire_op(op);
                        } else if let Some(native) = native {
                            let result = self.native_result(native(&args)?)?;
                            context.contribute_arg(Argument::Object(result));
                        }
                    }

                    Opcode::Return => {
                        extract_args!(op => [Argument::Object(object)]);
                        let object = object.clone().unwrap_transparent_reference()?;
                        self.leave_method(context, context_stack)?;

                        if let Some(last) = context_stack.pop() {
                            *context = last;
                            context.contribute_arg(Argument::Object(object.clone()));
                            context.retire_op(op);
                        } else {
                            /*
                             * If this is the top-most context, this is a `Return` from the actual
                             * method.
                             */
                            return Ok(object.clone());
                        }
                    }
                    Opcode::ObjectType => {
                        extract_args!(op => [Argument::Object(object)]);
                        let object_type = self.object_type(object.clone())?;
                        context.contribute_arg(Argument::Object(Object::Integer(object_type).wrap()));
                        context.retire_op(op);
                    }
                    Opcode::SizeOf => self.do_size_of(context, op)?,
                    Opcode::Index => self.do_index(context, op)?,
                    Opcode::BankField => {
                        extract_args!(op => [
                            Argument::TrackedPc(start_pc),
                            Argument::PkgLength(pkg_length),
                            Argument::Namestring(region_name),
                            Argument::Namestring(bank_name),
                            Argument::Object(bank_value),
                        ]);
                        let bank_value = bank_value.clone().unwrap_transparent_reference()?.as_integer()?;
                        let field_flags = context.next()?;

                        let (region, bank) = {
                            let namespace = self.namespace.lock();
                            let (_, region) = namespace.search(region_name, &context.current_scope)?;
                            let (_, bank) = namespace.search(bank_name, &context.current_scope)?;
                            (region, bank)
                        };

                        let kind = FieldUnitKind::Bank { region, bank, bank_value };
                        self.parse_field_list(context, kind, *start_pc, *pkg_length, field_flags)?;
                        context.retire_op(op);
                    }
                    Opcode::While => {
                        /*
                         * We've just evaluated the predicate for an iteration of a while loop. If
                         * false, skip over the rest of the loop, otherwise carry on.
                         */
                        extract_args!(op => [Argument::Object(predicate)]);
                        let predicate = predicate.clone().unwrap_transparent_reference()?.as_integer()?;

                        if predicate == 0 {
                            // Exit from the while loop by skipping out of the current block
                            if !matches!(context.current_block.kind, BlockKind::While { .. }) {
                                return Err(AmlError::Malformed);
                            }
                            context.leave_block()?;
                            context.retire_op(op);
                        }
                    }
                    Opcode::Match => {
                        extract_args!(op => [
                            Argument::Object(search_pkg),
                            Argument::MatchOp(opcode_a),
                            Argument::Object(operand_a),
                            Argument::MatchOp(opcode_b),
                            Argument::Object(operand_b),
                            Argument::Object(start_index)]
                        );

                        let search_pkg = search_pkg.clone().unwrap_transparent_reference()?;
                        let search_pkg_guard = search_pkg.try_read()?;
                        let Object::Package(ref pkg) = *search_pkg_guard else {
                            return Err(AmlError::ObjectNotOfExpectedType {
                                expected: ObjectType::Package,
                                got: search_pkg_guard.typ(),
                            });
                        };

                        let result = do_match(
                            pkg,
                            opcode_a,
                            operand_a.clone().unwrap_transparent_reference()?.as_integer()?,
                            opcode_b,
                            operand_b.clone().unwrap_transparent_reference()?.as_integer()?,
                            start_index.clone().unwrap_transparent_reference()?.as_integer()?,
                            self.integer_size,
                            |row| self.resolve_name_path(row.clone()),
                        )?;

                        context.contribute_arg(Argument::Object(Object::Integer(self.int(result)).wrap()));
                        context.retire_op(op);
                    }
                    _ => return Err(AmlError::Malformed),
                }
            }

            /*
             * Now that we've retired as many in-flight operations as we have arguments for, move
             * forward in the AML stream.
             */
            if context.in_flight.is_empty() {
                context.statement = (context.block_stack.len(), context.current_block.pc);
            }
            let opcode = match context.opcode() {
                Ok(opcode) => opcode,
                Err(AmlError::RunOutOfStream) => {
                    /*
                     * We've reached the end of the current block. What we should do about this
                     * depends on what type of block it was.
                     */
                    match &context.current_block.kind {
                        BlockKind::Table => {
                            break Ok(Object::Uninitialized.wrap());
                        }
                        BlockKind::Method { .. } => {
                            self.leave_method(context, context_stack)?;

                            if let Some(prev_context) = context_stack.pop() {
                                *context = prev_context;
                                continue;
                            } else {
                                /*
                                 * If there is no explicit `Return` op, the result is undefined. We
                                 * just return an uninitialized object.
                                 */
                                return Ok(Object::Uninitialized.wrap());
                            }
                        }
                        BlockKind::Scope { .. } => {
                            context.leave_block()?;
                            // Go round the loop again to get the next opcode for the new block
                            continue;
                        }
                        BlockKind::Package => {
                            /*
                             * We've reached the end of the package. The in-flight op may have
                             * already been completed in the case of the package specifying all of
                             * its elements, or reach the end of the block here if it does not.
                             *
                             * In the latter case, fill in the rest of the package with
                             * *distinct* uninitialized objects, and go round again to complete the
                             * in-flight op.
                             */
                            if let Some(package_op) = context.in_flight.last_mut()
                                && package_op.op == Opcode::Package
                            {
                                let num_elements_left =
                                    package_op.expected_arguments.saturating_sub(package_op.arguments.len());
                                for _ in 0..num_elements_left {
                                    package_op.arguments.push(Argument::Object(Object::Uninitialized.wrap()));
                                }
                            } else {
                                return Err(AmlError::Malformed);
                            }

                            // XXX: don't remove the package's block. Refer to completion of
                            // package ops for rationale here.
                            continue;
                        }
                        BlockKind::VarPackage => {
                            if let Some(package_op) = context.in_flight.last_mut()
                                && package_op.op == Opcode::VarPackage
                            {
                                let num_elements_left = {
                                    let Some(Argument::Object(total_elements)) = package_op.arguments.first()
                                    else {
                                        return Err(AmlError::Malformed);
                                    };
                                    let total_elements =
                                        total_elements.clone().unwrap_transparent_reference()?.as_integer()?
                                            as usize;

                                    // Update the expected number of arguments to terminate the in-flight op
                                    package_op.expected_arguments = package_op.arguments.len();
                                    package_size(total_elements)?.saturating_sub(package_op.arguments.len() - 1)
                                };

                                for _ in 0..num_elements_left {
                                    package_op.arguments.push(Argument::Object(Object::Uninitialized.wrap()));
                                }
                            } else {
                                return Err(AmlError::Malformed);
                            }

                            // As above, leave the package's block.
                            continue;
                        }
                        BlockKind::IfThenBranch => {
                            context.leave_block()?;

                            /*
                             * Check for an else-branch, and skip over it. We need to handle the
                             * case here where there isn't a next byte - that just means the `If`
                             * is the last op in a block.
                             */
                            const DEF_ELSE_OP: u8 = 0xa1;
                            match context.peek() {
                                Ok(DEF_ELSE_OP) => {
                                    context.next()?;
                                    let start_pc = context.current_block.pc;
                                    let else_length = context.pkglength()?;
                                    context.current_block.pc += context.remaining(start_pc, else_length)?;
                                }
                                Ok(_) => (),
                                Err(AmlError::RunOutOfStream) => (),
                                Err(other) => Err(other)?,
                            };

                            continue;
                        }
                        BlockKind::While { .. } => {
                            self.continue_loop(context)?;
                            continue;
                        }
                    }
                }
                Err(other_err) => return Err(other_err),
            };
            match opcode {
                Opcode::Zero => {
                    /*
                     * This represents a `Zero` operand that should create an `Integer` operand in
                     * most places, but could also encode a `NullName` if we are expecting a
                     * `Target`. We handle the latter in logic for stores to targets.
                     */
                    context.contribute_arg(Argument::Object(Object::Integer(0).wrap()));
                }
                Opcode::One => {
                    context.contribute_arg(Argument::Object(Object::Integer(1).wrap()));
                }
                Opcode::MatchOp(opcode) => {
                    if context.expecting_match_opcode() {
                        context.contribute_arg(Argument::MatchOp(opcode));
                    } else {
                        Err(AmlError::IllegalOpcode(opcode as u16))?
                    }
                }
                Opcode::Ones => {
                    context.contribute_arg(Argument::Object(self.truth(true).wrap()));
                }
                Opcode::Alias => {
                    let source = context.namestring()?;
                    let alias = context.namestring()?;

                    let mut namespace = self.namespace.lock();
                    let (_, object) = namespace.search(&source, &context.current_scope)?;
                    let alias = alias.resolve(&context.current_scope)?;
                    namespace.create_alias(alias, object)?;
                }
                Opcode::Name => {
                    let name = context.namestring()?;
                    context.start(OpInFlight::new_with(
                        Opcode::Name,
                        vec![Argument::Namestring(name)],
                        &[ResolveBehaviour::Placeholder, ResolveBehaviour::TermArg],
                    ));
                }
                Opcode::BytePrefix => {
                    let value = context.next()?;
                    context.contribute_arg(Argument::Object(Object::Integer(value as u64).wrap()));
                }
                Opcode::WordPrefix => {
                    let value = context.next_u16()?;
                    context.contribute_arg(Argument::Object(Object::Integer(value as u64).wrap()));
                }
                Opcode::DWordPrefix => {
                    let value = context.next_u32()?;
                    context.contribute_arg(Argument::Object(Object::Integer(value as u64).wrap()));
                }
                Opcode::StringPrefix => {
                    let str_start = context.current_block.pc;
                    while context.next()? != b'\0' {}
                    let bytes = &context.current_block.stream()[str_start..(context.current_block.pc - 1)];
                    object_size(bytes.len())?;
                    let str = core::str::from_utf8(bytes).map_err(|_| AmlError::Malformed)?.to_string();
                    context.contribute_arg(Argument::Object(Object::String(str).wrap()));
                }
                Opcode::QWordPrefix => {
                    let value = context.next_u64()?;
                    context.contribute_arg(Argument::Object(Object::Integer(self.int(value)).wrap()));
                }
                Opcode::Scope => {
                    let start_pc = context.current_block.pc;
                    let pkg_length = context.pkglength()?;
                    let name = context.namestring()?;

                    let remaining_length = context.remaining(start_pc, pkg_length)?;

                    let new_scope = self.namespace.lock().search_for_level(&name, &context.current_scope)?;

                    let old_scope = mem::replace(&mut context.current_scope, new_scope);
                    context.start_new_block(BlockKind::Scope { old_scope }, remaining_length)?;
                }
                Opcode::Buffer => {
                    let start_pc = context.current_block.pc;
                    let pkg_length = context.pkglength()?;
                    context.start(OpInFlight::new_with(
                        Opcode::Buffer,
                        vec![Argument::TrackedPc(start_pc), Argument::PkgLength(pkg_length)],
                        &[ResolveBehaviour::Placeholder, ResolveBehaviour::Placeholder, ResolveBehaviour::TermArg],
                    ));
                }
                Opcode::Package => {
                    let start_pc = context.current_block.pc;
                    let pkg_length = context.pkglength()?;
                    let num_elements = context.next()?;

                    let remaining_length = context.remaining(start_pc, pkg_length)?;

                    /*
                     * We now need to interpret an arbitrary number of package elements, bounded by
                     * the remaining pkglength. This may be less than `num_elements` - the
                     * remaining elements of the package are uninitialized. We utilise a
                     * combination of a block to manage the pkglength, plus an in-flight op to
                     * store interpreted arguments.
                     */
                    context.start(OpInFlight::new_dynamic(
                        Opcode::Package,
                        num_elements as usize,
                        &[ResolveBehaviour::AsPackageElements],
                    ));
                    context.start_new_block(BlockKind::Package, remaining_length)?;
                }
                Opcode::VarPackage => {
                    let start_pc = context.current_block.pc;
                    let pkg_length = context.pkglength()?;
                    let remaining_length = context.remaining(start_pc, pkg_length)?;

                    /*
                     * For variable packages, we're first going to parse a `TermArg` that encodes,
                     * dynamically, how many elements the package will have. We then accept as many
                     * elements as remain in the block, and we'll sort out how many are supposed to
                     * be in the package later.
                     */
                    context.start(OpInFlight::new_dynamic(
                        Opcode::VarPackage,
                        usize::MAX,
                        &[ResolveBehaviour::TermArg, ResolveBehaviour::AsPackageElements],
                    ));
                    context.start_new_block(BlockKind::VarPackage, remaining_length)?;
                }
                Opcode::Method => {
                    let start_pc = context.current_block.pc;
                    let pkg_length = context.pkglength()?;
                    let name = context.namestring()?;
                    let flags = MethodFlags(context.next()?);

                    let code_len = context.remaining(start_pc, pkg_length)?;
                    let code = context.current_block.stream()
                        [context.current_block.pc..(context.current_block.pc + code_len)]
                        .into();
                    context.current_block.pc += code_len;

                    let name = name.resolve(&context.current_scope)?;
                    self.namespace
                        .lock()
                        .insert(name.clone(), Object::Method { code, flags, scope: name }.wrap())?;
                }
                Opcode::External => {
                    let _name = context.namestring()?;
                    let _object_type = context.next()?;
                    let _arg_count = context.next()?;
                }
                Opcode::Mutex => {
                    let name = context.namestring()?;
                    let sync_level = context.next()?;

                    let name = name.resolve(&context.current_scope)?;
                    let mutex = Handle(self.next_mutex.fetch_add(1, Ordering::Relaxed) as u32);
                    self.namespace.lock().insert(name, Object::Mutex { mutex, sync_level }.wrap())?;
                }
                Opcode::Event => {
                    let name = context.namestring()?;

                    let name = name.resolve(&context.current_scope)?;
                    self.namespace.lock().insert(name, Object::Event(Arc::new(AtomicU64::new(0))).wrap())?;
                }
                Opcode::LoadTable => {
                    context.start(OpInFlight::new(Opcode::LoadTable, &[ResolveBehaviour::TermArg; 6]));
                }
                Opcode::Load => {
                    let name = context.namestring()?;
                    context.start(OpInFlight::new_with(
                        Opcode::Load,
                        vec![Argument::Namestring(name)],
                        &[ResolveBehaviour::Target],
                    ));
                }
                Opcode::Stall => context.start(OpInFlight::new(Opcode::Stall, &[ResolveBehaviour::TermArg])),
                Opcode::Sleep => context.start(OpInFlight::new(Opcode::Sleep, &[ResolveBehaviour::TermArg])),
                Opcode::Acquire => context.start(OpInFlight::new(opcode, &[ResolveBehaviour::SuperName])),
                Opcode::Release => context.start(OpInFlight::new(opcode, &[ResolveBehaviour::SuperName])),
                Opcode::Signal => context.start(OpInFlight::new(opcode, &[ResolveBehaviour::SuperName])),
                Opcode::Wait => context
                    .start(OpInFlight::new(opcode, &[ResolveBehaviour::SuperName, ResolveBehaviour::TermArg])),
                Opcode::Reset => context.start(OpInFlight::new(opcode, &[ResolveBehaviour::SuperName])),
                Opcode::Notify => context
                    .start(OpInFlight::new(opcode, &[ResolveBehaviour::SuperName, ResolveBehaviour::TermArg])),
                Opcode::FromBCD | Opcode::ToBCD => {
                    context.start(OpInFlight::new(opcode, &[ResolveBehaviour::TermArg, ResolveBehaviour::Target]))
                }
                Opcode::Revision => {
                    context.contribute_arg(Argument::Object(Object::Integer(INTERPRETER_REVISION).wrap()));
                }
                Opcode::Debug => context.contribute_arg(Argument::Object(Object::Debug.wrap())),
                Opcode::Fatal => {
                    let typ = context.next()?;
                    let code = context.next_u32()?;
                    context.start(OpInFlight::new_with(
                        Opcode::Fatal,
                        vec![Argument::ByteData(typ), Argument::DWordData(code)],
                        &[ResolveBehaviour::Placeholder, ResolveBehaviour::Placeholder, ResolveBehaviour::TermArg],
                    ));
                }
                Opcode::Timer => {
                    // Time has to be monotonically-increasing, in 100ns units
                    let time = self.handler.nanos_since_boot() / 100;
                    context.contribute_arg(Argument::Object(Object::Integer(time).wrap()));
                }
                Opcode::OpRegion => {
                    let name = context.namestring()?;
                    let region_space = context.next()?;
                    context.start(OpInFlight::new_with(
                        Opcode::OpRegion,
                        vec![Argument::Namestring(name), Argument::ByteData(region_space)],
                        &[
                            ResolveBehaviour::Placeholder,
                            ResolveBehaviour::Placeholder,
                            ResolveBehaviour::TermArg,
                            ResolveBehaviour::TermArg,
                        ],
                    ));
                }
                Opcode::DataRegion => {
                    let name = context.namestring()?;
                    context.start(OpInFlight::new_with(
                        Opcode::DataRegion,
                        vec![Argument::Namestring(name)],
                        &[
                            ResolveBehaviour::Placeholder,
                            ResolveBehaviour::TermArg,
                            ResolveBehaviour::TermArg,
                            ResolveBehaviour::TermArg,
                        ],
                    ));
                }
                Opcode::Field => {
                    let start_pc = context.current_block.pc;
                    let pkg_length = context.pkglength()?;
                    let region_name = context.namestring()?;
                    let field_flags = context.next()?;

                    let (_, region) = self.namespace.lock().search(&region_name, &context.current_scope)?.clone();
                    let kind = FieldUnitKind::Normal { region };
                    self.parse_field_list(context, kind, start_pc, pkg_length, field_flags)?;
                }
                Opcode::BankField => {
                    let start_pc = context.current_block.pc;
                    let pkg_length = context.pkglength()?;
                    let region_name = context.namestring()?;
                    let bank_name = context.namestring()?;

                    context.start(OpInFlight::new_with(
                        Opcode::BankField,
                        vec![
                            Argument::TrackedPc(start_pc),
                            Argument::PkgLength(pkg_length),
                            Argument::Namestring(region_name),
                            Argument::Namestring(bank_name),
                        ],
                        &[
                            ResolveBehaviour::Placeholder,
                            ResolveBehaviour::Placeholder,
                            ResolveBehaviour::Placeholder,
                            ResolveBehaviour::Placeholder,
                            ResolveBehaviour::TermArg,
                        ],
                    ));
                }
                Opcode::IndexField => {
                    let start_pc = context.current_block.pc;
                    let pkg_length = context.pkglength()?;
                    let index_name = context.namestring()?;
                    let data_name = context.namestring()?;
                    let field_flags = context.next()?;

                    let (index, data) = {
                        let namespace = self.namespace.lock();
                        let (_, index) = namespace.search(&index_name, &context.current_scope)?;
                        let (_, data) = namespace.search(&data_name, &context.current_scope)?;
                        (index, data)
                    };

                    if let Object::FieldUnit(ref data_fu) = *data.try_read()? {
                        if data_fu.flags.access_type_bytes()? < FieldFlags(field_flags).access_type_bytes()? {
                            // On ACPICA this causes reads/writes to be truncated to the width of
                            // the data register.
                            //
                            // The issue comes from this part of the spec:
                            // "The value written to the IndexName register is defined to be a byte
                            // offset that is aligned on an AccessType boundary."
                            //
                            // Consider the case where the index field is WordAcc but the data
                            // register is ByteAcc. Only even numbers could be written to the index
                            // register - multiples of width of word (2 bytes). But to access the
                            // high byte of the word for the field, we'd need to write an odd number
                            // to the index register. Which is not compatible with the spec.
                            //
                            // The ASL writer shouldn't have allowed this. And it seems that most
                            // uses of IndexField are ByteAcc all around. So whatever strange
                            // behaviour we allow is probably OK.
                            //
                            // But warn the user, just in case.
                            trace!("Data field access width is smaller than normal field width at {:?}", start_pc);
                        }
                    } else {
                        trace!("Wrong data field type in IndexField: {:?}", data);
                    };

                    let kind = FieldUnitKind::Index { index, data };
                    self.parse_field_list(context, kind, start_pc, pkg_length, field_flags)?;
                }
                Opcode::Device | Opcode::ThermalZone => {
                    let start_pc = context.current_block.pc;
                    let pkg_length = context.pkglength()?;
                    let name = context.namestring()?;

                    let remaining_length = context.remaining(start_pc, pkg_length)?;

                    let new_scope = name.resolve(&context.current_scope)?;
                    let (kind, object) = match opcode {
                        Opcode::Device => (NamespaceLevelKind::Device, Object::Device),
                        Opcode::ThermalZone => (NamespaceLevelKind::ThermalZone, Object::ThermalZone),
                        _ => return Err(AmlError::Malformed),
                    };
                    let mut namespace = self.namespace.lock();
                    namespace.add_level(new_scope.clone(), kind)?;
                    namespace.insert(new_scope.clone(), object.wrap())?;

                    let old_scope = mem::replace(&mut context.current_scope, new_scope);
                    context.start_new_block(BlockKind::Scope { old_scope }, remaining_length)?;
                }
                Opcode::Processor => {
                    let start_pc = context.current_block.pc;
                    let pkg_length = context.pkglength()?;
                    let name = context.namestring()?;
                    let proc_id = context.next()?;
                    let pblk_address = context.next_u32()?;
                    let pblk_length = context.next()?;

                    let remaining_length = context.remaining(start_pc, pkg_length)?;

                    let new_scope = name.resolve(&context.current_scope)?;
                    let object = Object::Processor { proc_id, pblk_address, pblk_length };
                    let mut namespace = self.namespace.lock();
                    namespace.add_level(new_scope.clone(), NamespaceLevelKind::Processor)?;
                    namespace.insert(new_scope.clone(), object.wrap())?;

                    let old_scope = mem::replace(&mut context.current_scope, new_scope);
                    context.start_new_block(BlockKind::Scope { old_scope }, remaining_length)?;
                }
                Opcode::PowerRes => {
                    let start_pc = context.current_block.pc;
                    let pkg_length = context.pkglength()?;
                    let name = context.namestring()?;
                    let system_level = context.next()?;
                    let resource_order = context.next_u16()?;

                    let remaining_length = context.remaining(start_pc, pkg_length)?;

                    let new_scope = name.resolve(&context.current_scope)?;
                    let object = Object::PowerResource { system_level, resource_order };
                    let mut namespace = self.namespace.lock();
                    namespace.add_level(new_scope.clone(), NamespaceLevelKind::PowerResource)?;
                    namespace.insert(new_scope.clone(), object.wrap())?;

                    let old_scope = mem::replace(&mut context.current_scope, new_scope);
                    context.start_new_block(BlockKind::Scope { old_scope }, remaining_length)?;
                }
                Opcode::Local(local) => {
                    let local = context.locals[local as usize].clone();
                    context.contribute_arg(Argument::Object(
                        Object::Reference { kind: ReferenceKind::Local, inner: local }.wrap(),
                    ));
                }
                Opcode::Arg(arg) => {
                    let arg = context.args[arg as usize].clone();
                    let behaviour = context
                        .in_flight
                        .last()
                        .map(|op| op.resolve_behaviour())
                        .unwrap_or(ResolveBehaviour::TermArg);
                    let arg = if behaviour == ResolveBehaviour::TermArg { arg.read_arg_value()?.0 } else { arg };
                    context.contribute_arg(Argument::Object(arg));
                }
                Opcode::Store => context.start(OpInFlight::new(
                    Opcode::Store,
                    &[ResolveBehaviour::TermArg, ResolveBehaviour::SuperName],
                )),
                Opcode::CopyObject => context.start(OpInFlight::new(
                    Opcode::CopyObject,
                    &[ResolveBehaviour::TermArg, ResolveBehaviour::SimpleName],
                )),
                Opcode::RefOf => context.start(OpInFlight::new(Opcode::RefOf, &[ResolveBehaviour::SuperName])),
                Opcode::CondRefOf => context.start(OpInFlight::new(
                    opcode,
                    &[ResolveBehaviour::SuperNameIfExists, ResolveBehaviour::Target],
                )),

                Opcode::DualNamePrefix
                | Opcode::MultiNamePrefix
                | Opcode::Digit(_)
                | Opcode::NameChar(_)
                | Opcode::RootChar
                | Opcode::ParentPrefixChar => {
                    context.current_block.pc -= 1;
                    let name = context.namestring()?;

                    let behaviour = context
                        .in_flight
                        .last()
                        .map(|op| op.resolve_behaviour())
                        .unwrap_or(ResolveBehaviour::TermArg);
                    match behaviour {
                        // XXX: `NullName` is handled separately given its ambiguity with `Zero`
                        ResolveBehaviour::SimpleName | ResolveBehaviour::SuperName | ResolveBehaviour::Target => {
                            let object = self.namespace.lock().search(&name, &context.current_scope);
                            match object {
                                Ok((_resolved_name, object)) => {
                                    context.contribute_arg(Argument::Object(
                                        Object::Reference { kind: ReferenceKind::Named, inner: object }.wrap(),
                                    ));
                                }
                                Err(err) => Err(err)?,
                            }
                        }
                        ResolveBehaviour::SuperNameIfExists => {
                            let object = self.namespace.lock().search(&name, &context.current_scope);
                            match object {
                                Ok((_resolved_name, object)) => {
                                    context.contribute_arg(Argument::Object(object));
                                }
                                Err(AmlError::ObjectDoesNotExist(_)) => {
                                    let reference = Object::Reference {
                                        kind: ReferenceKind::Unresolved,
                                        inner: Object::String(name.to_string()).wrap(),
                                    };
                                    context.contribute_arg(Argument::Object(reference.wrap()));
                                }
                                Err(err) => Err(err)?,
                            }
                        }
                        ResolveBehaviour::TermArg => {
                            let object = self.namespace.lock().search(&name, &context.current_scope);
                            match object {
                                Ok((resolved_name, object)) => {
                                    let (method_flags, field, buffer_field) = match &*object.try_read()? {
                                        Object::Method { flags, .. } | Object::NativeMethod { flags, .. } => {
                                            (Some(*flags), None, None)
                                        }
                                        Object::FieldUnit(field) => (None, Some(field.clone()), None),
                                        descriptor @ Object::BufferField { .. } => {
                                            (None, None, Some(descriptor.clone()))
                                        }
                                        _ => (None, None, None),
                                    };
                                    if let Some(flags) = method_flags {
                                        context.start(OpInFlight::new_with_dynamic(
                                            Opcode::InternalMethodCall,
                                            vec![Argument::Object(object), Argument::Namestring(resolved_name)],
                                            flags.arg_count(),
                                            &[
                                                ResolveBehaviour::Placeholder,
                                                ResolveBehaviour::Placeholder,
                                                ResolveBehaviour::TermArg,
                                                ResolveBehaviour::TermArg,
                                                ResolveBehaviour::TermArg,
                                                ResolveBehaviour::TermArg,
                                                ResolveBehaviour::TermArg,
                                                ResolveBehaviour::TermArg,
                                                ResolveBehaviour::TermArg,
                                                ResolveBehaviour::TermArg,
                                            ],
                                        ))
                                    } else if let Some(field) = field {
                                        let value = self.do_field_read(&field)?;
                                        context.contribute_arg(Argument::Object(value));
                                    } else if let Some(field) = buffer_field {
                                        let value = field.read_buffer_field(self.integer_size)?;
                                        context.contribute_arg(Argument::Object(value.wrap()));
                                    } else {
                                        context.contribute_arg(Argument::Object(object));
                                    }
                                }
                                Err(err) => Err(err)?,
                            }
                        }
                        ResolveBehaviour::AsPackageElements => {
                            // Copy pure data into independent slots; descriptors/references do no eager I/O.
                            let resolved = self.namespace.lock().search(&name, &context.current_scope);
                            let object = match resolved {
                                Ok((_, object))
                                    if matches!(
                                        &*object.try_read()?,
                                        Object::Integer(_)
                                            | Object::String(_)
                                            | Object::Buffer(_)
                                            | Object::Package(_)
                                    ) =>
                                {
                                    let op = context.in_flight.last_mut().ok_or(AmlError::Malformed)?;
                                    self.copy_within(&*object.try_read()?, &mut op.copy_left, 0)?
                                }
                                Ok((_, object)) => Object::Reference { kind: ReferenceKind::Named, inner: object },
                                Err(AmlError::ObjectDoesNotExist(_) | AmlError::LevelDoesNotExist(_)) => {
                                    Object::NamePath { name, scope: context.current_scope.clone() }
                                }
                                Err(error) => return Err(error),
                            };
                            context.contribute_arg(Argument::Object(object.wrap()));
                        }
                        ResolveBehaviour::Placeholder => {
                            return Err(AmlError::Malformed);
                        }
                        ResolveBehaviour::MatchOpcode => Err(AmlError::InvalidArgType)?,
                    }
                }

                Opcode::Add
                | Opcode::Subtract
                | Opcode::Multiply
                | Opcode::ShiftLeft
                | Opcode::ShiftRight
                | Opcode::Mod
                | Opcode::Nand
                | Opcode::And
                | Opcode::Or
                | Opcode::Nor
                | Opcode::Xor
                | Opcode::Concat => {
                    context.start(OpInFlight::new(
                        opcode,
                        &[ResolveBehaviour::TermArg, ResolveBehaviour::TermArg, ResolveBehaviour::Target],
                    ));
                }

                Opcode::Divide => context.start(OpInFlight::new(
                    Opcode::Divide,
                    &[
                        ResolveBehaviour::TermArg,
                        ResolveBehaviour::TermArg,
                        ResolveBehaviour::Target,
                        ResolveBehaviour::Target,
                    ],
                )),
                Opcode::Increment | Opcode::Decrement => {
                    context.start(OpInFlight::new(opcode, &[ResolveBehaviour::SuperName]))
                }
                Opcode::Not => context
                    .start(OpInFlight::new(Opcode::Not, &[ResolveBehaviour::TermArg, ResolveBehaviour::Target])),
                Opcode::FindSetLeftBit | Opcode::FindSetRightBit => {
                    context.start(OpInFlight::new(opcode, &[ResolveBehaviour::TermArg, ResolveBehaviour::Target]))
                }
                // Resolve as a SuperName so BufferField and FieldUnit objects are not read eagerly
                // as TermArgs; DerefOf handles those reads itself when executing the opcode.
                Opcode::DerefOf => context.start(OpInFlight::new(opcode, &[ResolveBehaviour::SuperName])),
                Opcode::ConcatRes => context.start(OpInFlight::new(
                    opcode,
                    &[ResolveBehaviour::TermArg, ResolveBehaviour::TermArg, ResolveBehaviour::Target],
                )),
                Opcode::SizeOf => context.start(OpInFlight::new(opcode, &[ResolveBehaviour::SuperName])),
                Opcode::Index => context.start(OpInFlight::new(
                    opcode,
                    &[ResolveBehaviour::TermArg, ResolveBehaviour::TermArg, ResolveBehaviour::Target],
                )),
                Opcode::Match => context.start(OpInFlight::new(
                    opcode,
                    &[
                        ResolveBehaviour::TermArg,
                        ResolveBehaviour::MatchOpcode,
                        ResolveBehaviour::TermArg,
                        ResolveBehaviour::MatchOpcode,
                        ResolveBehaviour::TermArg,
                        ResolveBehaviour::TermArg,
                    ],
                )),

                Opcode::CreateBitField
                | Opcode::CreateByteField
                | Opcode::CreateWordField
                | Opcode::CreateDWordField
                | Opcode::CreateQWordField => {
                    context.start(OpInFlight::new(opcode, &[ResolveBehaviour::TermArg; 2]))
                }
                Opcode::CreateField => {
                    context.start(OpInFlight::new(Opcode::CreateField, &[ResolveBehaviour::TermArg; 3]))
                }

                Opcode::LNot => {
                    context.start(OpInFlight::new(Opcode::LNot, &[ResolveBehaviour::TermArg]));
                }

                Opcode::LAnd
                | Opcode::LOr
                | Opcode::LNotEqual
                | Opcode::LLessEqual
                | Opcode::LGreaterEqual
                | Opcode::LEqual
                | Opcode::LGreater
                | Opcode::LLess => {
                    context.start(OpInFlight::new(opcode, &[ResolveBehaviour::TermArg; 2]));
                }

                Opcode::ToBuffer | Opcode::ToDecimalString | Opcode::ToHexString | Opcode::ToInteger => {
                    context.start(OpInFlight::new(opcode, &[ResolveBehaviour::TermArg, ResolveBehaviour::Target]))
                }
                Opcode::ToString => context.start(OpInFlight::new(
                    opcode,
                    &[ResolveBehaviour::TermArg, ResolveBehaviour::TermArg, ResolveBehaviour::Target],
                )),

                Opcode::ObjectType => context.start(OpInFlight::new(opcode, &[ResolveBehaviour::SuperName])),
                Opcode::Mid => context.start(OpInFlight::new(
                    Opcode::Mid,
                    &[
                        ResolveBehaviour::TermArg,
                        ResolveBehaviour::TermArg,
                        ResolveBehaviour::TermArg,
                        ResolveBehaviour::Target,
                    ],
                )),
                Opcode::If => {
                    let start_pc = context.current_block.pc;
                    let then_length = context.pkglength()?;
                    context.start(OpInFlight::new_with(
                        Opcode::If,
                        vec![Argument::TrackedPc(start_pc), Argument::PkgLength(then_length)],
                        &[ResolveBehaviour::Placeholder, ResolveBehaviour::Placeholder, ResolveBehaviour::TermArg],
                    ));
                }
                Opcode::Else => return Err(AmlError::ElseFoundWithoutCorrespondingIf),
                Opcode::While => {
                    let start_pc = context.current_block.pc;
                    let pkg_length = context.pkglength()?;
                    let remaining_length = context.remaining(start_pc, pkg_length)?;
                    context.start_new_block(
                        BlockKind::While { start_pc: context.current_block.pc },
                        remaining_length,
                    )?;
                    context.start(OpInFlight::new(Opcode::While, &[ResolveBehaviour::TermArg]));
                }
                Opcode::Continue => {
                    self.continue_loop(context)?;
                }
                Opcode::Break => {
                    // Looked at first, so that an error leaves the blocks as they are.
                    if !context.in_loop() {
                        return Err(AmlError::BreakOutsideOfWhile);
                    }
                    while !matches!(context.current_block.kind, BlockKind::While { .. }) {
                        context.leave_block()?;
                    }
                    context.leave_block()?;
                }
                Opcode::Return => context.start(OpInFlight::new(Opcode::Return, &[ResolveBehaviour::TermArg])),
                Opcode::Noop => {}
                Opcode::Breakpoint => {}

                Opcode::InternalMethodCall => return Err(AmlError::Malformed),
            }
        }
    }

    fn parse_field_list(
        &self,
        context: &mut MethodContext,
        kind: FieldUnitKind,
        start_pc: usize,
        pkg_length: usize,
        mut flags: u8,
    ) -> Result<(), AmlError> {
        const RESERVED_FIELD: u8 = 0x00;
        const ACCESS_FIELD: u8 = 0x01;
        const CONNECT_FIELD: u8 = 0x02;
        const EXTENDED_ACCESS_FIELD: u8 = 0x03;

        let mut field_offset: usize = 0;
        context.remaining(start_pc, pkg_length)?;

        while context.current_block.pc < (start_pc + pkg_length) {
            self.handler.step()?;
            match context.next()? {
                RESERVED_FIELD => {
                    let length = context.pkglength()?;
                    field_offset += length;
                }
                ACCESS_FIELD => {
                    /*
                     * These aren't actually fields themselves, but are created by `AccessAs` AML
                     * elements. They change the access type and attributes for remaining fields in
                     * the list.
                     */
                    let access_type = context.next()?;
                    let _access_attrib = context.next()?;
                    flags.set_bits(0..4, access_type & 0xf);
                }
                EXTENDED_ACCESS_FIELD => {
                    let access_type = context.next()?;
                    let _extended_access_attrib = context.next()?;
                    let _access_length = context.next()?;
                    flags.set_bits(0..4, access_type & 0xf);
                    trace!("Ignoring extended attributes and length in ExtendedAccessField");
                }
                CONNECT_FIELD => {
                    // A connection to a serial bus or GPIO: read past it, the host refuses those.
                    const BUFFER_OP: u8 = 0x11;
                    if context.peek()? == BUFFER_OP {
                        context.next()?;
                        let start = context.current_block.pc;
                        let length = context.pkglength()?;
                        context.current_block.pc += context.remaining(start, length)?;
                    } else {
                        context.namestring()?;
                    }
                }
                _ => {
                    context.current_block.pc -= 1;
                    // TODO: this should only ever be a nameseg really...
                    let field_name = context.namestring()?;
                    let field_length = context.pkglength()?;

                    let field = Object::FieldUnit(FieldUnit {
                        kind: kind.clone(),
                        bit_index: field_offset,
                        bit_length: field_length,
                        flags: FieldFlags(flags),
                    });
                    self.namespace.lock().insert(field_name.resolve(&context.current_scope)?, field.wrap())?;

                    field_offset += field_length;
                }
            }
        }

        Ok(())
    }

    fn do_binary_maths(&self, context: &mut MethodContext, op: OpInFlight) -> Result<(), AmlError> {
        extract_args!(op => [Argument::Object(left), Argument::Object(right), Argument::Object(target)]);

        let left =
            left.clone().unwrap_transparent_reference()?.try_read()?.to_integer_implicit(self.integer_size)?;
        let right =
            right.clone().unwrap_transparent_reference()?.try_read()?.to_integer_implicit(self.integer_size)?;

        let result = match op.op {
            Opcode::Add => left.wrapping_add(right),
            Opcode::Subtract => left.wrapping_sub(right),
            Opcode::Multiply => left.wrapping_mul(right),
            // Shifting everything out gives zero, not a shift by the remainder.
            Opcode::ShiftLeft => u32::try_from(right).ok().and_then(|n| left.checked_shl(n)).unwrap_or(0),
            Opcode::ShiftRight => u32::try_from(right).ok().and_then(|n| left.checked_shr(n)).unwrap_or(0),
            Opcode::Mod => left.checked_rem(right).ok_or(AmlError::DivideByZero)?,
            Opcode::Nand => !(left & right),
            Opcode::And => left & right,
            Opcode::Or => left | right,
            Opcode::Nor => !(left | right),
            Opcode::Xor => left ^ right,
            _ => return Err(AmlError::Malformed),
        };

        let result = Object::Integer(self.int(result)).wrap();
        let result = self.do_store(target.clone(), result)?;
        context.contribute_arg(Argument::Object(result));
        context.retire_op(op);
        Ok(())
    }

    fn do_divide(&self, context: &mut MethodContext, op: OpInFlight) -> Result<(), AmlError> {
        extract_args!(op => [
            Argument::Object(dividend),
            Argument::Object(divisor),
            Argument::Object(remainder_target),
            Argument::Object(quotient_target)
        ]);

        let dividend =
            dividend.clone().unwrap_transparent_reference()?.try_read()?.to_integer_implicit(self.integer_size)?;
        let divisor =
            divisor.clone().unwrap_transparent_reference()?.try_read()?.to_integer_implicit(self.integer_size)?;
        let quotient = dividend.checked_div(divisor).ok_or(AmlError::DivideByZero)?;

        self.do_store(remainder_target.clone(), Object::Integer(dividend % divisor).wrap())?;
        let result = self.do_store(quotient_target.clone(), Object::Integer(quotient).wrap())?;
        context.contribute_arg(Argument::Object(result));
        context.retire_op(op);
        Ok(())
    }

    fn do_unary_maths(&self, context: &mut MethodContext, op: OpInFlight) -> Result<(), AmlError> {
        extract_args!(op => [Argument::Object(operand), Argument::Object(target)]);
        let operand = self.int(
            operand.clone().unwrap_transparent_reference()?.try_read()?.to_integer_implicit(self.integer_size)?,
        );

        let result = match op.op {
            // The position of the highest bit, counted from 1; 0 if there is none.
            Opcode::FindSetLeftBit => (u64::BITS - operand.leading_zeros()) as u64,
            Opcode::FindSetRightBit if operand == 0 => 0,
            Opcode::FindSetRightBit => (operand.trailing_zeros() + 1) as u64,
            Opcode::Not => self.int(!operand),
            _ => return Err(AmlError::Malformed),
        };

        let result = self.do_store(target.clone(), Object::Integer(result).wrap())?;
        context.contribute_arg(Argument::Object(result));
        context.retire_op(op);
        Ok(())
    }

    fn do_logical_op(&self, context: &mut MethodContext, op: OpInFlight) -> Result<(), AmlError> {
        if op.op == Opcode::LNot {
            extract_args!(op => [Argument::Object(operand)]);
            let operand = operand
                .clone()
                .unwrap_transparent_reference()?
                .try_read()?
                .to_integer_implicit(self.integer_size)?;
            context.contribute_arg(Argument::Object(self.truth(operand == 0).wrap()));
            context.retire_op(op);
            return Ok(());
        }

        extract_args!(op => [Argument::Object(left), Argument::Object(right)]);
        let left = left.clone().unwrap_transparent_reference()?;
        let right = right.clone().unwrap_transparent_reference()?;

        if matches!(op.op, Opcode::LAnd | Opcode::LOr) {
            let left = left.try_read()?.to_integer_implicit(self.integer_size)?;
            let right = right.try_read()?.to_integer_implicit(self.integer_size)?;
            let result = if op.op == Opcode::LAnd { left != 0 && right != 0 } else { left != 0 || right != 0 };
            context.contribute_arg(Argument::Object(self.truth(result).wrap()));
            context.retire_op(op);
            return Ok(());
        }

        let left_guard = left.try_read()?;
        let right_guard = right.try_read()?;
        // Make sure both sides are the same type.
        let mut converted_string = Object::String(String::new());
        let right = match *left_guard {
            Object::Integer(_) => &Object::Integer(right_guard.to_integer_implicit(self.integer_size)?),
            Object::String(_) if right_guard.typ() == ObjectType::String => &*right_guard,
            Object::String(_) => {
                converted_string.replace_with_implicit_casting(right_guard.clone(), self.integer_size)?;
                &converted_string
            }
            Object::Buffer(_) => match &*right_guard {
                Object::Buffer(_) => &*right_guard,
                _ => &Object::Buffer(right_guard.to_buffer_implicit(self.integer_size)?),
            },
            _ => Err(AmlError::InvalidOperationOnObject { op: Operation::LogicalOp, typ: left_guard.typ() })?,
        };

        let ordering = left_guard.aml_cmp(right);
        let result = match op.op {
            Opcode::LNotEqual => ordering?.is_ne(),
            Opcode::LLessEqual => ordering?.is_le(),
            Opcode::LGreaterEqual => ordering?.is_ge(),
            Opcode::LEqual => ordering?.is_eq(),
            Opcode::LGreater => ordering?.is_gt(),
            Opcode::LLess => ordering?.is_lt(),
            _ => return Err(AmlError::Malformed),
        };
        let result = self.truth(result);

        context.contribute_arg(Argument::Object(result.wrap()));
        context.retire_op(op);
        Ok(())
    }

    fn do_to_buffer(&self, context: &mut MethodContext, op: OpInFlight) -> Result<(), AmlError> {
        extract_args!(op => [Argument::Object(operand), Argument::Object(target)]);
        let operand = operand.clone().unwrap_transparent_reference()?;

        let result = match *operand.try_read()? {
            Object::Buffer(ref bytes) => Object::Buffer(bytes.clone()),
            Object::Integer(value) => {
                if self.integer_size == IntegerSize::EightBytes {
                    Object::Buffer(value.to_le_bytes().to_vec())
                } else {
                    Object::Buffer((value as u32).to_le_bytes().to_vec())
                }
            }
            Object::String(ref value) => {
                // XXX: an empty string is converted to an empty buffer, *without* the null-terminator
                if value.is_empty() {
                    Object::Buffer(vec![])
                } else {
                    object_size(value.len().checked_add(1).ok_or(AmlError::TooMuch(Limit::Size))?)?;
                    let mut bytes = value.as_bytes().to_vec();
                    bytes.push(b'\0');
                    Object::Buffer(bytes)
                }
            }
            _ => Err(AmlError::InvalidOperationOnObject {
                op: Operation::ToBuffer,
                typ: operand.try_read()?.typ(),
            })?,
        }
        .wrap();

        let result = self.do_store_result(target.clone(), result, false)?;
        context.contribute_arg(Argument::Object(result));
        context.retire_op(op);
        Ok(())
    }

    fn do_to_integer(&self, context: &mut MethodContext, op: OpInFlight) -> Result<(), AmlError> {
        extract_args!(op => [Argument::Object(operand), Argument::Object(target)]);
        let operand = operand.clone().unwrap_transparent_reference()?;

        let result = Object::Integer(operand.try_read()?.to_integer(self.integer_size)?).wrap();
        let result = self.do_store_result(target.clone(), result, false)?;
        context.contribute_arg(Argument::Object(result));
        context.retire_op(op);
        Ok(())
    }

    fn do_to_string(&self, context: &mut MethodContext, op: OpInFlight) -> Result<(), AmlError> {
        extract_args!(op => [Argument::Object(source), Argument::Object(length), Argument::Object(target)]);
        let source = source.clone().unwrap_transparent_reference()?;
        let source = source.try_read()?.to_buffer(self.integer_size)?;
        let length = length.clone().unwrap_transparent_reference()?.as_integer()? as usize;

        let result = if source.is_empty() {
            Object::String(String::new())
        } else {
            let mut buffer = source.split(|b| *b == b'\0').next().unwrap_or(&[]);
            if length < usize::MAX {
                buffer = &buffer[0..usize::min(length, buffer.len())];
            }
            let string = str::from_utf8(buffer).map_err(|_| AmlError::InvalidOperationOnObject {
                op: Operation::ToString,
                typ: ObjectType::Buffer,
            })?;
            Object::String(string.to_string())
        }
        .wrap();

        let result = self.do_store_result(target.clone(), result, false)?;
        context.contribute_arg(Argument::Object(result));
        context.retire_op(op);
        Ok(())
    }

    /// Perform a `ToDecimalString` or `ToHexString` operation
    fn do_to_dec_hex_string(&self, context: &mut MethodContext, op: OpInFlight) -> Result<(), AmlError> {
        extract_args!(op => [Argument::Object(operand), Argument::Object(target)]);
        let operand = operand.clone().unwrap_transparent_reference()?;

        let result = match *operand.try_read()? {
            Object::String(ref value) => Object::String(value.clone()),
            Object::Integer(value) => match op.op {
                Opcode::ToDecimalString => Object::String(value.to_string()),
                Opcode::ToHexString => Object::String(alloc::format!("{value:#X}")),
                _ => return Err(AmlError::Malformed),
            },
            Object::Buffer(ref bytes) => {
                if bytes.is_empty() {
                    Object::String(String::new())
                } else {
                    let length = bytes.iter().try_fold(bytes.len() - 1, |length, byte| {
                        let digits = match op.op {
                            Opcode::ToDecimalString => match byte {
                                0..=9 => 1,
                                10..=99 => 2,
                                _ => 3,
                            },
                            Opcode::ToHexString => 4,
                            _ => return Err(AmlError::Malformed),
                        };
                        length.checked_add(digits).ok_or(AmlError::TooMuch(Limit::Size))
                    })?;
                    object_size(length)?;
                    let mut string = String::with_capacity(length);
                    for (index, byte) in bytes.iter().enumerate() {
                        if index != 0 {
                            string.push(',');
                        }
                        let as_str = match op.op {
                            Opcode::ToDecimalString => alloc::format!("{byte}"),
                            Opcode::ToHexString => alloc::format!("{byte:#04X}"),
                            _ => return Err(AmlError::Malformed),
                        };
                        string.push_str(&as_str);
                    }
                    Object::String(string)
                }
            }
            _ => Err(AmlError::InvalidOperationOnObject {
                op: Operation::ToDecOrHexString,
                typ: operand.try_read()?.typ(),
            })?,
        }
        .wrap();

        let result = self.do_store_result(target.clone(), result, false)?;
        context.contribute_arg(Argument::Object(result));
        context.retire_op(op);
        Ok(())
    }

    fn do_mid(&self, context: &mut MethodContext, op: OpInFlight) -> Result<(), AmlError> {
        extract_args!(op => [Argument::Object(source), Argument::Object(index), Argument::Object(length), Argument::Object(target)]);
        let index = index.clone().unwrap_transparent_reference()?.as_integer()? as usize;
        let length = length.clone().unwrap_transparent_reference()?.as_integer()? as usize;

        let source = source.clone().unwrap_transparent_reference()?;
        let result = match *source.try_read()? {
            Object::String(ref string) => {
                if index >= string.len() {
                    Object::String(String::new())
                } else {
                    let upper = usize::min(index.saturating_add(length), string.len());
                    let chars = string.get(index..upper).ok_or(AmlError::IndexOutOfBounds)?;
                    Object::String(String::from(chars))
                }
            }
            Object::Buffer(ref buffer) => {
                if index >= buffer.len() {
                    Object::Buffer(vec![])
                } else {
                    let upper = usize::min(index.saturating_add(length), buffer.len());
                    let bytes = &buffer[index..upper];
                    Object::Buffer(bytes.to_vec())
                }
            }
            _ => Err(AmlError::InvalidOperationOnObject { op: Operation::Mid, typ: source.try_read()?.typ() })?,
        }
        .wrap();

        self.do_store(target.clone(), result.clone())?;
        context.contribute_arg(Argument::Object(result));
        context.retire_op(op);
        Ok(())
    }

    fn do_concat(&self, context: &mut MethodContext, op: OpInFlight) -> Result<(), AmlError> {
        extract_args!(op => [Argument::Object(source1), Argument::Object(source2), Argument::Object(target)]);
        let source1 = source1.clone().unwrap_transparent_reference()?;
        let source2 = source2.clone().unwrap_transparent_reference()?;

        fn resolve_as_string(obj: &Object, integer_size: IntegerSize) -> Result<String, AmlError> {
            Ok(match obj {
                Object::Uninitialized => "[Uninitialized Object]".to_string(),
                Object::Buffer(_) | Object::Integer(_) => {
                    let mut converted = Object::String(String::new());
                    converted.replace_with_implicit_casting(obj.clone(), integer_size)?;
                    let Object::String(string) = converted else { return Err(AmlError::Malformed) };
                    string
                }
                Object::BufferField { .. } => "[Buffer Field]".to_string(),
                Object::Device => "[Device]".to_string(),
                Object::Event(_) => "[Event]".to_string(),
                Object::FieldUnit(_) => "[Field]".to_string(),
                Object::Method { .. } | Object::NativeMethod { .. } => "[Control Method]".to_string(),
                Object::Mutex { .. } => "[Mutex]".to_string(),
                Object::Reference { inner, .. } => {
                    resolve_as_string(&*inner.clone().unwrap_reference()?.try_read()?, integer_size)?
                }
                // We can't resolve the name here, as we don't have access to the namespace
                Object::NamePath { name, .. } => name.to_string(),
                Object::OpRegion(_) => "[Operation Region]".to_string(),
                Object::Package(_) => "[Package]".to_string(),
                Object::PowerResource { .. } => "[Power Resource]".to_string(),
                Object::Processor { .. } => "[Processor]".to_string(),
                Object::RawDataBuffer => "[Raw Data Buffer]".to_string(),
                Object::String(value) => value.clone(),
                Object::ThermalZone => "[Thermal Zone]".to_string(),
                Object::Debug => "[Debug Object]".to_string(),
            })
        }

        let result = match source1.try_read()?.typ() {
            ObjectType::Integer => {
                let source1 = source1.as_integer()?;
                let source2 = source2.try_read()?.to_integer_implicit(self.integer_size)?;
                let mut buffer = Vec::new();
                if self.integer_size == IntegerSize::EightBytes {
                    buffer.extend_from_slice(&source1.to_le_bytes());
                    buffer.extend_from_slice(&source2.to_le_bytes());
                } else {
                    buffer.extend_from_slice(&(source1 as u32).to_le_bytes());
                    buffer.extend_from_slice(&(source2 as u32).to_le_bytes());
                }
                Object::Buffer(buffer).wrap()
            }
            ObjectType::Buffer => {
                let first_guard = source1.try_read()?;
                let first = first_guard.as_buffer()?;
                let second = source2.try_read()?.to_buffer_implicit(self.integer_size)?;
                object_size(first.len().checked_add(second.len()).ok_or(AmlError::TooMuch(Limit::Size))?)?;
                let mut buffer = first.to_vec();
                buffer.extend_from_slice(&second);
                Object::Buffer(buffer).wrap()
            }
            _ => {
                let source1 = resolve_as_string(&*source1.try_read()?, self.integer_size)?;
                let source2 = resolve_as_string(&*source2.try_read()?, self.integer_size)?;
                object_size(source1.len().checked_add(source2.len()).ok_or(AmlError::TooMuch(Limit::Size))?)?;
                Object::String(source1 + &source2).wrap()
            }
        };

        match *result.try_read()? {
            Object::Buffer(ref bytes) => object_size(bytes.len())?,
            Object::String(ref string) => object_size(string.len())?,
            _ => 0,
        };
        let result = self.do_store(target.clone(), result)?;
        context.contribute_arg(Argument::Object(result));
        context.retire_op(op);
        Ok(())
    }

    fn do_from_bcd(&self, context: &mut MethodContext, op: OpInFlight) -> Result<(), AmlError> {
        self.do_bcd(context, op, 16, 10)
    }

    fn do_to_bcd(&self, context: &mut MethodContext, op: OpInFlight) -> Result<(), AmlError> {
        self.do_bcd(context, op, 10, 16)
    }

    /// Read the digits in one base and write them in the other.
    fn do_bcd(&self, context: &mut MethodContext, op: OpInFlight, from: u64, to: u64) -> Result<(), AmlError> {
        extract_args!(op => [Argument::Object(value), Argument::Object(target)]);
        let mut value =
            value.clone().unwrap_transparent_reference()?.try_read()?.to_integer_implicit(self.integer_size)?;

        let mut result = 0u64;
        let mut place = 1u64;
        while value > 0 {
            result = result.wrapping_add((value % from).wrapping_mul(place));
            place = place.wrapping_mul(to);
            value /= from;
        }

        let result = self.do_store(target.clone(), Object::Integer(self.int(result)).wrap())?;
        context.contribute_arg(Argument::Object(result));
        context.retire_op(op);
        Ok(())
    }

    fn do_size_of(&self, context: &mut MethodContext, op: OpInFlight) -> Result<(), AmlError> {
        extract_args!(op => [Argument::Object(object)]);
        let object = self.resolve_name_path(object.clone())?;

        let result = match *object.try_read()? {
            Object::Buffer(ref buffer) => buffer.len(),
            Object::String(ref str) => str.len(),
            Object::Package(ref package) => package.len(),
            _ => Err(AmlError::InvalidOperationOnObject { op: Operation::SizeOf, typ: object.try_read()?.typ() })?,
        };

        context.contribute_arg(Argument::Object(Object::Integer(result as u64).wrap()));
        context.retire_op(op);
        Ok(())
    }

    fn do_index(&self, context: &mut MethodContext, op: OpInFlight) -> Result<(), AmlError> {
        extract_args!(op => [Argument::Object(object), Argument::Object(index_value), Argument::Object(target)]);
        let object = object.clone().unwrap_transparent_reference()?;
        let index_value = index_value.clone().unwrap_transparent_reference()?.as_integer()?;

        let result = match *object.try_read()? {
            Object::Buffer(ref buffer) => {
                if index_value as usize >= buffer.len() {
                    Err(AmlError::IndexOutOfBounds)?
                }

                Object::Reference {
                    kind: ReferenceKind::RefOf,
                    inner: Object::BufferField {
                        buffer: object.clone(),
                        offset: index_value as usize * 8,
                        length: 8,
                    }
                    .wrap(),
                }
            }
            Object::String(ref string) => {
                if index_value as usize >= string.len() {
                    Err(AmlError::IndexOutOfBounds)?
                }

                Object::Reference {
                    kind: ReferenceKind::RefOf,
                    inner: Object::BufferField {
                        buffer: object.clone(),
                        offset: index_value as usize * 8,
                        length: 8,
                    }
                    .wrap(),
                }
            }
            Object::Package(ref package) => {
                let Some(element) = package.get(index_value as usize) else { Err(AmlError::IndexOutOfBounds)? };
                Object::Reference { kind: ReferenceKind::Index, inner: element.clone() }
            }
            _ => Err(AmlError::IndexOutOfBounds)?,
        }
        .wrap();

        self.do_store(target.clone(), result.clone())?;
        context.contribute_arg(Argument::Object(result));
        context.retire_op(op);
        Ok(())
    }

    /// Resolve an object to the value it refers to, looking up `NamePath`s (i.e. names that were
    /// used as package elements) in the namespace. Objects that aren't references are returned
    /// unchanged.
    pub fn resolve_name_path(&self, object: WrappedObject) -> Result<WrappedObject, AmlError> {
        let mut object = object.unwrap_reference()?;

        /*
         * A name can resolve to another unresolved name, and firmware is free to make that
         * circular. Bound the number of indirections we follow rather than recursing.
         */
        for _ in 0..MAX_NAME_PATH_INDIRECTIONS {
            let (name, scope) = match *object.try_read()? {
                Object::NamePath { ref name, ref scope } => (name.clone(), scope.clone()),
                _ => return Ok(object.clone()),
            };
            let (_, resolved) = self.namespace.lock().search(&name, &scope)?;
            object = resolved.unwrap_reference()?;
        }

        Err(AmlError::NameResolutionLoop)
    }

    fn object_type(&self, object: WrappedObject) -> Result<u64, AmlError> {
        let object = self.resolve_name_path(object)?;

        // TODO: this should technically support scopes as well - this is less easy
        // (they should return `0`)
        Ok(match object.try_read()?.typ() {
            ObjectType::Uninitialized => 0,
            ObjectType::Integer => 1,
            ObjectType::String => 2,
            ObjectType::Buffer => 3,
            ObjectType::Package => 4,
            ObjectType::FieldUnit => 5,
            ObjectType::Device => 6,
            ObjectType::Event => 7,
            ObjectType::Method => 8,
            ObjectType::Mutex => 9,
            ObjectType::OpRegion => 10,
            ObjectType::PowerResource => 11,
            ObjectType::Processor => 12,
            ObjectType::ThermalZone => 13,
            ObjectType::BufferField => 14,
            // XXX: 15 is reserved
            ObjectType::Debug => 16,
            ObjectType::RawDataBuffer => 17,
            ObjectType::Reference => return Err(AmlError::NameResolutionLoop),
        })
    }

    pub fn do_deref_of(&self, object: WrappedObject, current_scope: &AmlName) -> Result<WrappedObject, AmlError> {
        let (object, arg_reference) =
            if matches!(&*object.try_read()?, Object::Reference { kind: ReferenceKind::Arg, .. }) {
                object.read_arg_value()?
            } else {
                (object, false)
            };
        let object = object.unwrap_transparent_reference()?;
        let through_reference = arg_reference || matches!(&*object.try_read()?, Object::Reference { .. });
        let object = if arg_reference { object } else { self.resolve_name_path(object)? };
        enum ReadTarget {
            Buffer(Object),
            Field(FieldUnit),
            Path(AmlName),
            Value,
        }
        let target = match &*object.try_read()? {
            descriptor @ Object::BufferField { .. } => ReadTarget::Buffer(descriptor.clone()),
            Object::FieldUnit(field) => ReadTarget::Field(field.clone()),
            Object::String(path) if !through_reference => ReadTarget::Path(AmlName::from_str(path)?),
            Object::Reference { .. } if !arg_reference => return Err(AmlError::NameResolutionLoop),
            _ => ReadTarget::Value,
        };
        match target {
            ReadTarget::Buffer(field) => Ok(field.read_buffer_field(self.integer_size)?.wrap()),
            ReadTarget::Field(field) => self.do_field_read(&field),
            ReadTarget::Path(path) => Ok(self.namespace.lock().search(&path, current_scope)?.1),
            ReadTarget::Value => Ok(object),
        }
    }

    /// Perform a store of `object` into `target`, matching the expected behaviour of `DefStore`,
    /// which depends on the target:
    ///    - Locals and Index references are overwritten, unless the Local or element contains a reference
    ///      (e.g. obtained via `RefOf`), in which case a store is performed to the referenced
    ///      object with implicit casting.
    ///    - Args are overwritten, unless they contain a reference, in which case the referenced
    ///      object is *usually* overwritten. References from Arg to Local without an intermediate
    ///      `RefOf` cause the Arg to be overwritten instead of the Local (see
    ///      [issue #313](https://github.com/rust-osdev/acpi/issues/313)).
    ///    - There is an exception to this, needed to match the Windows NT interpreter: if an Arg
    ///      referencing a Local is found whilst unwrapping a real reference (e.g. a Local holding
    ///      `RefOf(Arg0)`, where `Arg0` was itself passed a `Local` directly) and the final result
    ///      of unwrapping is a string, the string is modified instead of the Arg. This does not
    ///      apply if the Arg is the direct target of the store and only applies to Strings. (This
    ///      sounds odd, but is the Windows way)
    ///    - Named objects are stored into, with implicit casting
    ///
    /// This is complex so may be explained better by `tests/store.asl` and
    /// [`Object::unwrap_ref_for_store`]!
    fn do_store(&self, target: WrappedObject, object: WrappedObject) -> Result<WrappedObject, AmlError> {
        self.do_store_result(target, object, true)
    }

    /// Explicit data-type converters replace supported data targets without a second conversion.
    fn do_store_result(
        &self,
        target: WrappedObject,
        object: WrappedObject,
        implicit_conversion: bool,
    ) -> Result<WrappedObject, AmlError> {
        let object = object.unwrap_transparent_reference()?;
        let target_type = target.try_read()?.typ();
        if target_type == ObjectType::Reference {
            let (target_object, implicit_cast_reqd) = target.unwrap_ref_for_store(&self.object_token.lock())?;
            let target_type = target_object.try_read()?.typ();
            if !implicit_cast_reqd
                || (!implicit_conversion
                    && matches!(
                        target_type,
                        ObjectType::Integer | ObjectType::String | ObjectType::Buffer | ObjectType::Package
                    ))
            {
                // Copy before acquiring the exclusive destination guard: self-store is legal.
                let copy = self.copy_of(&*object.try_read()?)?;
                let mut destination = target_object.try_write(&self.object_token.lock())?;
                // The budget callback may reenter; never use an earlier data-type decision to
                // replace a subsequently installed field or namespace descriptor.
                if implicit_cast_reqd
                    && !matches!(
                        &*destination,
                        Object::Integer(_) | Object::String(_) | Object::Buffer(_) | Object::Package(_)
                    )
                {
                    return Err(AmlError::InvalidOperationOnObject {
                        op: Operation::Store,
                        typ: destination.typ(),
                    });
                }
                *destination = copy;
            } else {
                match target_type {
                    ObjectType::Integer | ObjectType::String | ObjectType::Buffer => {
                        let copy = object.try_read()?.clone();
                        target_object
                            .try_write(&self.object_token.lock())?
                            .replace_with_implicit_casting(copy, self.integer_size)?;
                    }
                    ObjectType::Package if matches!(&*object.try_read()?, Object::Package(_)) => {
                        let copy = self.copy_of(&*object.try_read()?)?;
                        let mut destination = target_object.try_write(&self.object_token.lock())?;
                        if !matches!(&*destination, Object::Package(_)) {
                            return Err(AmlError::InvalidOperationOnObject {
                                op: Operation::Store,
                                typ: destination.typ(),
                            });
                        }
                        *destination = copy;
                    }
                    ObjectType::BufferField => {
                        let value = object.try_read()?.to_buffer(IntegerSize::EightBytes)?;
                        let mut field = target_object.try_read()?.clone();
                        field.write_buffer_field(&value, &self.object_token.lock())?;
                    }
                    ObjectType::FieldUnit => {
                        let field = match &*target_object.try_read()? {
                            Object::FieldUnit(field) => field.clone(),
                            _ => return Err(AmlError::Malformed),
                        };
                        let characters = match &*object.try_read()? {
                            Object::String(text) => {
                                object_size(text.len())?;
                                Some(text.as_bytes().to_vec())
                            }
                            _ => None,
                        };
                        if let Some(characters) = characters {
                            self.with_field_lock(&field, || {
                                for character in characters {
                                    self.handler.step()?;
                                    self.do_field_write_unlocked(
                                        &field,
                                        Object::Integer(u64::from(character)).wrap(),
                                    )?;
                                }
                                Ok(())
                            })?;
                        } else {
                            self.do_field_write(&field, object.clone())?;
                        }
                    }
                    typ => return Err(AmlError::InvalidOperationOnObject { op: Operation::Store, typ }),
                }
            }
        } else if target_type != ObjectType::Debug && !matches!(&*target.try_read()?, Object::Integer(0)) {
            return Err(AmlError::InvalidOperationOnObject { op: Operation::Store, typ: target_type });
        }
        Ok(object)
    }

    /// Copy the supported destination with source reads completed before exclusive mutation.
    fn do_copy_object(&self, target: WrappedObject, object: WrappedObject) -> Result<WrappedObject, AmlError> {
        let dst = target.unwrap_ref_for_copyobject(&self.object_token.lock())?;
        let object = object.unwrap_transparent_reference()?;
        let typ = dst.try_read()?.typ();
        if matches!(typ, ObjectType::FieldUnit | ObjectType::BufferField) {
            let source_type = object.try_read()?.typ();
            if !matches!(source_type, ObjectType::Integer | ObjectType::Buffer) {
                return Err(AmlError::ObjectNotOfExpectedType { expected: ObjectType::Integer, got: source_type });
            }
        }
        match typ {
            ObjectType::BufferField => {
                let value = object.try_read()?.to_buffer(self.integer_size)?;
                let mut field = dst.try_read()?.clone();
                field.write_buffer_field(&value, &self.object_token.lock())?;
            }
            ObjectType::FieldUnit => {
                let field = match &*dst.try_read()? {
                    Object::FieldUnit(field) => field.clone(),
                    _ => return Err(AmlError::Malformed),
                };
                self.do_field_write(&field, object.clone())?;
            }
            _ => {
                let copy = self.copy_of(&*object.try_read()?)?;
                *dst.try_write(&self.object_token.lock())? = copy;
            }
        }
        Ok(object)
    }

    /// A copy that shares no element of a package with the original. References stay references.
    fn copy_of(&self, object: &Object) -> Result<Object, AmlError> {
        self.copy_within(object, &mut { MAX_COPY }, 0)
    }

    fn copy_within(&self, object: &Object, left: &mut usize, depth: usize) -> Result<Object, AmlError> {
        self.handler.step()?;
        let size = match object {
            Object::Buffer(bytes) => bytes.len(),
            Object::String(text) => text.len(),
            _ => 1,
        };
        *left = left.checked_sub(size).ok_or(AmlError::TooMuch(Limit::Size))?;
        let Object::Package(list) = object else {
            return Ok(object.clone());
        };
        if depth == MAX_COPY_DEPTH {
            return Err(AmlError::TooMuch(Limit::Size));
        }
        let list = list.iter().map(|element| {
            Ok(match &*element.try_read()? {
                Object::Reference { .. } => element.clone(),
                element => self.copy_within(element, left, depth + 1)?.wrap(),
            })
        });
        Ok(Object::Package(list.collect::<Result<_, AmlError>>()?))
    }

    /// Do a read from a field by performing one or more well-formed accesses to the underlying
    /// operation regions, and then shifting and masking the resulting value as appropriate. Will
    /// return either an `Integer` or `Buffer` as appropriate, guided by the size of the field
    /// and expected integer size (as per the DSDT revision).
    fn do_field_read(&self, field: &FieldUnit) -> Result<WrappedObject, AmlError> {
        self.with_field_lock(field, || self.do_field_read_unlocked(field))
    }

    fn do_field_write(&self, field: &FieldUnit, value: WrappedObject) -> Result<(), AmlError> {
        // Detach only a bounded Buffer source before any lock or field-handler callback.
        let buffer = match &*value.try_read()? {
            Object::Buffer(bytes) => {
                object_size(bytes.len())?;
                Some(bytes.clone())
            }
            _ => None,
        };
        self.with_field_lock(field, || {
            let Some(buffer) = buffer else {
                return self.do_field_write_unlocked(field, value);
            };
            // Preserve the existing single-write empty/zero-width behavior without a zero-step loop.
            if buffer.is_empty() || field.bit_length == 0 {
                return self.do_field_write_unlocked(field, Object::Buffer(buffer).wrap());
            }
            let bits = buffer.len().checked_mul(8).ok_or(AmlError::TooMuch(Limit::Size))?;
            let mut offset = 0;
            while offset < bits {
                self.handler.step()?;
                let chunk_bits = field.bit_length.min(bits - offset);
                let mut chunk = vec![0; object_size(chunk_bits.div_ceil(8))?];
                object::copy_bits(&buffer, offset, &mut chunk, 0, chunk_bits);
                self.do_field_write_unlocked(field, Object::Buffer(chunk).wrap())?;
                offset = offset.checked_add(chunk_bits).ok_or(AmlError::TooMuch(Limit::Size))?;
            }
            Ok(())
        })
    }

    /// Some fields are shared with the firmware and ask for its lock.
    fn with_field_lock<T>(
        &self,
        field: &FieldUnit,
        access: impl FnOnce() -> Result<T, AmlError>,
    ) -> Result<T, AmlError> {
        if !field.flags.lock_rule() {
            return access();
        }
        self.handler.lock_firmware(true)?;
        let result = access();
        self.handler.lock_firmware(false)?;
        result
    }

    /// The register field of a bank or index field. Only a plain field can be one here, so that
    /// reading it never goes deeper.
    fn plain_field(object: &WrappedObject) -> Result<FieldUnit, AmlError> {
        match &*object.try_read()? {
            Object::FieldUnit(field) if matches!(field.kind, FieldUnitKind::Normal { .. }) => Ok(field.clone()),
            _ => Err(AmlError::Malformed),
        }
    }

    fn do_field_read_unlocked(&self, field: &FieldUnit) -> Result<WrappedObject, AmlError> {
        let needs_buffer = field.bit_length > (self.integer_size as usize * 8);
        let access_width_bits = field.flags.access_type_bytes()? * 8;

        trace!("AML field read. Field = {:?}", field);

        enum Output {
            Integer([u8; 8]),
            Buffer(Vec<u8>),
        }
        let mut output = if needs_buffer {
            Output::Buffer(vec![0; object_size(field.bit_length.div_ceil(8))?])
        } else {
            Output::Integer([0; 8])
        };
        let output_bytes = match &mut output {
            Output::Buffer(bytes) => bytes.as_mut_slice(),
            Output::Integer(value) => value,
        };

        let (read_region, index_field_idx) = match field.kind {
            FieldUnitKind::Normal { ref region } => (region.clone(), 0),
            FieldUnitKind::Bank { ref region, ref bank, bank_value } => {
                let bank = Self::plain_field(bank)?;
                self.do_field_write(&bank, Object::Integer(bank_value).wrap())?;
                (region.clone(), 0)
            }
            FieldUnitKind::Index { index: _, ref data } => {
                let data = Self::plain_field(data)?;
                let FieldUnitKind::Normal { region } = &data.kind else {
                    return Err(AmlError::Malformed);
                };
                let reg_idx = object::align_down(field.bit_index, access_width_bits) / 8;
                (region.clone(), reg_idx)
            }
        };
        let read_region = match &*read_region.try_read()? {
            Object::OpRegion(region) => region.clone(),
            _ => return Err(AmlError::Malformed),
        };

        /*
         * TODO: it might be worth having a fast path here for reads that don't do weird
         * unaligned accesses, which I'm guessing might be relatively common on real
         * hardware? Eg. single native read + mask
         */

        /*
         * Break the field read into native reads that respect the region's access width.
         * Copy each potentially-unaligned part into the destination's bit range.
         */
        let native_accesses_needed =
            (field.bit_length + (field.bit_index % access_width_bits)).div_ceil(access_width_bits);
        let mut read_so_far = 0;
        for i in 0..native_accesses_needed {
            self.handler.step()?;
            // Advance the read pointer. For Index fields, this also means updating the Index
            // register.
            let aligned_offset = match field.kind {
                FieldUnitKind::Normal { .. } | FieldUnitKind::Bank { .. } => {
                    object::align_down(field.bit_index + i * access_width_bits, access_width_bits)
                }
                FieldUnitKind::Index { ref index, ref data } => {
                    // Update index register
                    let index = Self::plain_field(index)?;
                    let data = Self::plain_field(data)?;
                    self.do_field_write(
                        &index,
                        Object::Integer((index_field_idx + i * (access_width_bits / 8)) as u64).wrap(),
                    )?;

                    // The offset is always that of the data register, as we always read from the
                    // base of the data register.
                    data.bit_index
                }
            };

            let raw = self.do_native_region_read(&read_region, aligned_offset / 8, access_width_bits / 8)?;
            let src_index = if i == 0 { field.bit_index % access_width_bits } else { 0 };
            let remaining_length = field.bit_length - read_so_far;
            let length = if i == 0 {
                usize::min(remaining_length, access_width_bits - (field.bit_index % access_width_bits))
            } else {
                usize::min(remaining_length, access_width_bits)
            };

            object::copy_bits(&raw.to_le_bytes(), src_index, output_bytes, read_so_far, length);
            read_so_far += length;
        }

        match output {
            Output::Buffer(bytes) => Ok(Object::Buffer(bytes).wrap()),
            Output::Integer(value) => Ok(Object::Integer(u64::from_le_bytes(value)).wrap()),
        }
    }

    fn do_field_write_unlocked(&self, field: &FieldUnit, value: WrappedObject) -> Result<(), AmlError> {
        trace!("AML field write. Field = {:?}. Value = {}", field, value);

        let value_bytes = match &*value.try_read()? {
            Object::Integer(value) => value.to_le_bytes().to_vec(),
            Object::Buffer(bytes) => {
                object_size(bytes.len())?;
                bytes.clone()
            }
            other => Err(AmlError::ObjectNotOfExpectedType { expected: ObjectType::Integer, got: other.typ() })?,
        };
        let access_width_bits = field.flags.access_type_bytes()? * 8;

        // In this tuple:
        // - write_region is the region that the data will be written to.
        // - index_field_idx is the initial index to write into the Index register of an index
        //   field. For all other field types it is unused and set to zero.
        let (write_region, index_field_idx) = match field.kind {
            FieldUnitKind::Normal { ref region } => (region.clone(), 0),
            FieldUnitKind::Bank { ref region, ref bank, bank_value } => {
                let bank = Self::plain_field(bank)?;
                self.do_field_write(&bank, Object::Integer(bank_value).wrap())?;
                (region.clone(), 0)
            }
            FieldUnitKind::Index { index: _, ref data } => {
                let data = Self::plain_field(data)?;
                let FieldUnitKind::Normal { region: data_region } = &data.kind else {
                    return Err(AmlError::Malformed);
                };
                let reg_idx = object::align_down(field.bit_index, access_width_bits) / 8;
                (data_region.clone(), reg_idx)
            }
        };
        let write_region = match &*write_region.try_read()? {
            Object::OpRegion(region) => region.clone(),
            _ => return Err(AmlError::Malformed),
        };

        // TODO: maybe also a fast path for writes

        let native_accesses_needed =
            (field.bit_length + (field.bit_index % access_width_bits)).div_ceil(access_width_bits);
        let mut written_so_far = 0;

        for i in 0..native_accesses_needed {
            self.handler.step()?;
            // Advance the write pointer... For normal and bank fields this is straightforward. For
            // Index fields, this involves updating the index register.
            let aligned_offset = match field.kind {
                FieldUnitKind::Normal { .. } | FieldUnitKind::Bank { .. } => {
                    object::align_down(field.bit_index + i * access_width_bits, access_width_bits)
                }
                FieldUnitKind::Index { ref index, ref data } => {
                    // Update index register
                    let index = Self::plain_field(index)?;
                    let data = Self::plain_field(data)?;
                    self.do_field_write(
                        &index,
                        Object::Integer((index_field_idx + i * (access_width_bits / 8)) as u64).wrap(),
                    )?;

                    // The offset is always that of the data register, as we always read from the
                    // base of the data register.
                    data.bit_index
                }
            };
            let dst_index = if i == 0 { field.bit_index % access_width_bits } else { 0 };

            /*
             * If we're not going to write a whole native access, respect the field's
             * update rule. If we're meant to preserve the surrounding bits, we need to do
             * a read first.
             */
            let mut bytes = if dst_index > 0 || (field.bit_length - written_so_far) < access_width_bits {
                match field.flags.update_rule() {
                    FieldUpdateRule::Preserve => self
                        .do_native_region_read(&write_region, aligned_offset / 8, access_width_bits / 8)?
                        .to_le_bytes(),
                    FieldUpdateRule::WriteAsOnes => [0xff; 8],
                    FieldUpdateRule::WriteAsZeros => [0; 8],
                }
            } else {
                [0; 8]
            };

            let remaining_length = field.bit_length - written_so_far;
            let length = if i == 0 {
                usize::min(remaining_length, access_width_bits - (field.bit_index % access_width_bits))
            } else {
                usize::min(remaining_length, access_width_bits)
            };

            object::copy_bits(&value_bytes, written_so_far, &mut bytes, dst_index, length);
            self.do_native_region_write(
                &write_region,
                aligned_offset / 8,
                access_width_bits / 8,
                u64::from_le_bytes(bytes),
            )?;
            written_so_far += length;
        }

        Ok(())
    }

    /// One access of the host. `offset` and `length` are in bytes.
    fn do_native_region_read(&self, region: &OpRegion, offset: usize, length: usize) -> Result<u64, AmlError> {
        self.handler.read(region.space, region.place(offset, length)?, length as u8)
    }

    fn do_native_region_write(
        &self,
        region: &OpRegion,
        offset: usize,
        length: usize,
        value: u64,
    ) -> Result<(), AmlError> {
        self.handler.write(region.space, region.place(offset, length)?, length as u8, value)
    }

    /// Unwind invocation journals, including names outside the method's own subtree.
    fn give_up(&self, context: &MethodContext, above: &[MethodContext], keep: usize) {
        for context in [context].into_iter().chain(above.get(keep..).unwrap_or_default().iter().rev()) {
            if context.method_scope().is_some() {
                self.namespace.lock().leave_method();
            }
        }
    }

    fn leave_method(&self, context: &MethodContext, _above: &[MethodContext]) -> Result<(), AmlError> {
        if context.method_scope().is_some() {
            self.namespace.lock().leave_method();
        }
        Ok(())
    }

    /// Return to the beginning of a While loop - either because `Continue` was executed or
    /// because we reached the end of the While block.
    fn continue_loop(&self, context: &mut MethodContext) -> Result<(), AmlError> {
        if !context.in_loop() {
            return Err(AmlError::ContinueOutsideOfWhile);
        }
        loop {
            if let BlockKind::While { start_pc } = context.current_block.kind {
                context.current_block.pc = start_pc;
                break;
            }
            context.leave_block()?;
        }

        context.start(OpInFlight::new(Opcode::While, &[ResolveBehaviour::TermArg]));
        Ok(())
    }
}

/// A `MethodContext` represents a piece of running AML code - either a real method, or the
/// top-level of an AML table.
struct MethodContext {
    current_block: Block,
    block_stack: Vec<Block>,
    in_flight: Vec<OpInFlight>,
    args: [WrappedObject; 8],
    locals: [WrappedObject; 8],
    current_scope: AmlName,
    /// Where the present statement began: the number of blocks around it and its place.
    statement: (usize, usize),

    _method: Option<WrappedObject>,
}

struct Block {
    /// Shared: a block is a range of its method or table, not a copy of it.
    stream: Arc<[u8]>,
    end: usize,
    pc: usize,
    kind: BlockKind,
}

impl Block {
    fn stream(&self) -> &[u8] {
        &self.stream[..self.end]
    }
}

#[derive(PartialEq, Debug)]
pub enum BlockKind {
    Table,
    Method {
        method_scope: AmlName,
    },
    Scope {
        old_scope: AmlName,
    },
    Package,
    VarPackage,
    /// Used for executing the then-branch of an `DefIfElse`. After finishing, it will check for
    /// and skip over an else-branch, if present.
    IfThenBranch,
    While {
        start_pc: usize,
    },
}

/// A `ResolveBehaviour` describes how a name at the top-level should be resolved as part of an
/// operation.
#[derive(Clone, Copy, PartialEq, Debug)]
enum ResolveBehaviour {
    /// Attempt to resolve the name to an object that has already been defined. There are generally
    /// no forward definitions in AML, so this is the usual resolution behaviour for most operands.
    TermArg,
    /// Resolve a name to reference an object. This is used when an operation needs to operate on
    /// the object itself, rather than evaluate it to a value (for example, given a `FieldUnit`, `TermArg` would read a
    /// value from the field, while this would resolve to the `FieldUnit` itself. Can be a name,
    /// argument, or local.
    SimpleName,
    /// Like a `SimpleName`, but can also be the `Debug` object or an operation that produces a
    /// reference.
    SuperName,
    /// Behaves the same as `SuperName` if the object exists, but resolves successfully to an
    /// unresolved reference if the object does not exist. Used by `DefCondRefOf`.
    SuperNameIfExists,
    /// `SuperName`, but can also be `NullName`
    Target,
    /// Surrogate argument, used by `DefPackage` and `DefVarPackage`. Only one of these is emitted,
    /// but represents parsing of potentially many package elements. Names in packages refer to the
    /// named object. Existing pure data is copied within the package's shared budget; field
    /// descriptors and actual references retain their existing access policy. Missing names keep
    /// their scope for later resolution, including across tables.
    AsPackageElements,
    /// Used with [`OpInFlight::new_with`] to represent arguments that have already been resolved
    /// when an operation enters flight.
    Placeholder,
    /// The match statement takes two single byte arguments - the "match opcode".
    MatchOpcode,
}

#[derive(Debug)]
struct OpInFlight {
    op: Opcode,
    expected_arguments: usize,
    arguments: Vec<Argument>,
    resolve_behaviour: &'static [ResolveBehaviour],
    copy_left: usize,
}

#[derive(Debug)]
enum Argument {
    Object(WrappedObject),
    Namestring(AmlName),
    ByteData(u8),
    DWordData(u32),
    TrackedPc(usize),
    PkgLength(usize),
    MatchOp(MatchOp),
}

impl OpInFlight {
    /// Creates a new `OpInFlight`. The number of expected arguments is inferred from the number of
    /// `ResolveBehaviour`s passed.
    pub fn new(op: Opcode, resolve_behaviour: &'static [ResolveBehaviour]) -> OpInFlight {
        OpInFlight {
            op,
            expected_arguments: resolve_behaviour.len(),
            arguments: Vec::new(),
            resolve_behaviour,
            copy_left: MAX_COPY,
        }
    }

    /// Creates a new `OpInFlight` with the given number of expected arguments. This should be used
    /// when the correct number of expected arguments differs from the number of
    /// `ResolveBehaviour`s passed.
    pub fn new_dynamic(
        op: Opcode,
        expected_arguments: usize,
        resolve_behaviour: &'static [ResolveBehaviour],
    ) -> OpInFlight {
        OpInFlight { op, expected_arguments, arguments: Vec::new(), resolve_behaviour, copy_left: MAX_COPY }
    }

    /// Creates a new `OpInFlight` with a number of arguments that have already been interpreted,
    /// and is expecting some `more` arguments.
    pub fn new_with_dynamic(
        op: Opcode,
        arguments: Vec<Argument>,
        more: usize,
        resolve_behaviour: &'static [ResolveBehaviour],
    ) -> OpInFlight {
        OpInFlight {
            op,
            expected_arguments: arguments.len() + more,
            arguments,
            resolve_behaviour,
            copy_left: MAX_COPY,
        }
    }

    /// Creates a new `OpInFlight` with a number of arguments that have already been interpreted,
    /// and is expecting more - the number of remaining arguments is inferred from the number of
    /// `ResolveBehaviour`s passed (with existing arguments marked as
    /// `ResolveBehaviour::Placeholder`).
    pub fn new_with(
        op: Opcode,
        arguments: Vec<Argument>,
        resolve_behaviour: &'static [ResolveBehaviour],
    ) -> OpInFlight {
        OpInFlight {
            op,
            expected_arguments: resolve_behaviour.len(),
            arguments,
            resolve_behaviour,
            copy_left: MAX_COPY,
        }
    }

    /// Get the desired `ResolveBehaviour` for the argument currently being interpreted
    fn resolve_behaviour(&self) -> ResolveBehaviour {
        if let Some(behaviour) = self.resolve_behaviour.get(self.arguments.len()) {
            *behaviour
        } else if self.op == Opcode::Package || (self.op == Opcode::VarPackage && !self.arguments.is_empty()) {
            ResolveBehaviour::AsPackageElements
        } else {
            ResolveBehaviour::Placeholder
        }
    }
}

impl MethodContext {
    fn new_from_table(stream: &[u8]) -> MethodContext {
        let block = Block { stream: stream.into(), end: stream.len(), pc: 0, kind: BlockKind::Table };
        MethodContext {
            current_block: block,
            block_stack: Vec::new(),
            in_flight: Vec::new(),
            args: core::array::from_fn(|_| {
                Object::Reference { kind: ReferenceKind::Arg, inner: Object::Uninitialized.wrap() }.wrap()
            }),
            locals: core::array::from_fn(|_| Object::Uninitialized.wrap()),
            current_scope: AmlName::root(),
            statement: (0, 0),
            _method: None,
        }
    }

    fn new_from_method(
        method: WrappedObject,
        args: Vec<WrappedObject>,
        scope: AmlName,
    ) -> Result<MethodContext, AmlError> {
        if let Object::Method { code, flags, .. } = &*method.try_read()? {
            if args.len() != flags.arg_count() {
                return Err(AmlError::MethodArgCountIncorrect);
            }
            let block = Block {
                stream: code.clone(),
                end: code.len(),
                pc: 0,
                kind: BlockKind::Method { method_scope: scope.clone() },
            };
            let args = core::array::from_fn(|i| {
                let inner = args.get(i).cloned().unwrap_or_else(|| Object::Uninitialized.wrap());
                Object::Reference { kind: ReferenceKind::Arg, inner }.wrap()
            });
            let context = MethodContext {
                current_block: block,
                block_stack: Vec::new(),
                in_flight: Vec::new(),
                args,
                locals: core::array::from_fn(|_| Object::Uninitialized.wrap()),
                current_scope: scope,
                statement: (0, 0),
                _method: Some(method.clone()),
            };
            Ok(context)
        } else {
            Err(AmlError::ObjectNotOfExpectedType { expected: ObjectType::Method, got: method.try_read()?.typ() })
        }
    }

    fn contribute_arg(&mut self, arg: Argument) {
        if let Some(in_flight) = self.in_flight.last_mut()
            && in_flight.arguments.len() < in_flight.expected_arguments
        {
            in_flight.arguments.push(arg);
        }
    }

    /// Start a new `InFlightOp`.
    fn start(&mut self, op: OpInFlight) {
        trace!(
            "START OP: {:?}, args: {:?}, with {} more needed ({:?})",
            op.op,
            op.arguments,
            op.expected_arguments - op.arguments.len(),
            op.resolve_behaviour
        );
        self.in_flight.push(op);
    }

    fn retire_op(&mut self, op: OpInFlight) {
        trace!("RETIRE OP: {:?}, args: {:?}", op.op, op.arguments);
    }

    fn start_new_block(&mut self, kind: BlockKind, length: usize) -> Result<(), AmlError> {
        let pc = self.current_block.pc;
        let end = pc + length;
        if end > self.current_block.end {
            return Err(AmlError::RunOutOfStream);
        }
        let block = Block { stream: self.current_block.stream.clone(), end, pc, kind };
        self.current_block.pc = end;
        self.block_stack.push(mem::replace(&mut self.current_block, block));
        Ok(())
    }

    /// Go to the end of the present statement, with everything in it and its `Else`.
    fn skip_statement(&mut self) -> Result<(), AmlError> {
        let (depth, start) = self.statement;
        self.in_flight.clear();
        while self.block_stack.len() > depth {
            self.leave_block()?;
        }
        let reached = mem::replace(&mut self.current_block.pc, start);
        match self.opcode()? {
            Opcode::Scope
            | Opcode::Device
            | Opcode::Processor
            | Opcode::PowerRes
            | Opcode::ThermalZone
            | Opcode::Method
            | Opcode::Field
            | Opcode::IndexField
            | Opcode::BankField
            | Opcode::If
            | Opcode::While => self.skip_package()?,
            // It has no length of its own. What is left of it are values that nobody uses.
            _ => self.current_block.pc = reached,
        }
        const ELSE_OP: u8 = 0xa1;
        if self.peek() == Ok(ELSE_OP) {
            self.next()?;
            self.skip_package()?;
        }
        Ok(())
    }

    fn skip_package(&mut self) -> Result<(), AmlError> {
        let start = self.current_block.pc;
        let length = self.pkglength()?;
        self.current_block.pc += self.remaining(start, length)?;
        Ok(())
    }

    fn leave_block(&mut self) -> Result<(), AmlError> {
        let outer = self.block_stack.pop().ok_or(AmlError::Malformed)?;
        if let BlockKind::Scope { old_scope } = mem::replace(&mut self.current_block, outer).kind {
            self.current_scope = old_scope;
        }
        Ok(())
    }

    /// What is left of a package that began at `start` with the stated length. Never beyond the
    /// block that it lies in.
    fn remaining(&self, start: usize, length: usize) -> Result<usize, AmlError> {
        let block = &self.current_block;
        match (start + length).checked_sub(block.pc) {
            Some(rest) if start + length <= block.end => Ok(rest),
            _ => Err(AmlError::Malformed),
        }
    }

    fn in_loop(&self) -> bool {
        let mut blocks = self.block_stack.iter().chain([&self.current_block]);
        blocks.any(|block| matches!(block.kind, BlockKind::While { .. }))
    }

    fn method_scope(&self) -> Option<&AmlName> {
        self.block_stack.iter().chain([&self.current_block]).find_map(|block| match &block.kind {
            BlockKind::Method { method_scope } => Some(method_scope),
            _ => None,
        })
    }

    fn opcode(&mut self) -> Result<Opcode, AmlError> {
        let opcode: u16 = match self.next()? {
            0x5b => {
                let ext = self.next()?;
                (0x5b << 8) as u16 | ext as u16
            }
            other => other as u16,
        };

        // Opcodes Zero and One overlap with the Match Opcodes that are only used in the match
        // expression. It's reasonable to assume that if Zero or One appear at the time we expect a
        // Match Opcode, then they *are* Match Opcodes instead of regular arguments.
        Ok(match opcode {
            0x00 => {
                if self.expecting_match_opcode() {
                    Opcode::MatchOp(MatchOp::MTR)
                } else {
                    Opcode::Zero
                }
            }
            0x01 => {
                if self.expecting_match_opcode() {
                    Opcode::MatchOp(MatchOp::MEQ)
                } else {
                    Opcode::One
                }
            }
            0x02 => Opcode::MatchOp(MatchOp::MLE),
            0x03 => Opcode::MatchOp(MatchOp::MLT),
            0x04 => Opcode::MatchOp(MatchOp::MGE),
            0x05 => Opcode::MatchOp(MatchOp::MGT),
            0x06 => Opcode::Alias,
            0x08 => Opcode::Name,
            0x0a => Opcode::BytePrefix,
            0x0b => Opcode::WordPrefix,
            0x0c => Opcode::DWordPrefix,
            0x0d => Opcode::StringPrefix,
            0x0e => Opcode::QWordPrefix,
            0x10 => Opcode::Scope,
            0x11 => Opcode::Buffer,
            0x12 => Opcode::Package,
            0x13 => Opcode::VarPackage,
            0x14 => Opcode::Method,
            0x15 => Opcode::External,
            0x2e => Opcode::DualNamePrefix,
            0x2f => Opcode::MultiNamePrefix,
            0x30..=0x39 => Opcode::Digit(opcode as u8),    // b'0'..=b'9'
            0x41..=0x5a => Opcode::NameChar(opcode as u8), // b'A'..=b'Z'
            0x5b01 => Opcode::Mutex,
            0x5b02 => Opcode::Event,
            0x5b12 => Opcode::CondRefOf,
            0x5b13 => Opcode::CreateField,
            0x5b1f => Opcode::LoadTable,
            0x5b20 => Opcode::Load,
            0x5b21 => Opcode::Stall,
            0x5b22 => Opcode::Sleep,
            0x5b23 => Opcode::Acquire,
            0x5b24 => Opcode::Signal,
            0x5b25 => Opcode::Wait,
            0x5b26 => Opcode::Reset,
            0x5b27 => Opcode::Release,
            0x5b28 => Opcode::FromBCD,
            0x5b29 => Opcode::ToBCD,
            0x5b30 => Opcode::Revision,
            0x5b31 => Opcode::Debug,
            0x5b32 => Opcode::Fatal,
            0x5b33 => Opcode::Timer,
            0x5b80 => Opcode::OpRegion,
            0x5b81 => Opcode::Field,
            0x5b82 => Opcode::Device,
            0x5b83 => Opcode::Processor,
            0x5b84 => Opcode::PowerRes,
            0x5b85 => Opcode::ThermalZone,
            0x5b86 => Opcode::IndexField,
            0x5b87 => Opcode::BankField,
            0x5b88 => Opcode::DataRegion,
            0x5c => Opcode::RootChar,
            0x5e => Opcode::ParentPrefixChar,
            0x5f => Opcode::NameChar(b'_'),
            0x60..=0x67 => Opcode::Local(opcode as u8 - 0x60),
            0x68..=0x6e => Opcode::Arg(opcode as u8 - 0x68),
            0x70 => Opcode::Store,
            0x71 => Opcode::RefOf,
            0x72 => Opcode::Add,
            0x73 => Opcode::Concat,
            0x74 => Opcode::Subtract,
            0x75 => Opcode::Increment,
            0x76 => Opcode::Decrement,
            0x77 => Opcode::Multiply,
            0x78 => Opcode::Divide,
            0x79 => Opcode::ShiftLeft,
            0x7a => Opcode::ShiftRight,
            0x7b => Opcode::And,
            0x7c => Opcode::Nand,
            0x7d => Opcode::Or,
            0x7e => Opcode::Nor,
            0x7f => Opcode::Xor,
            0x80 => Opcode::Not,
            0x81 => Opcode::FindSetLeftBit,
            0x82 => Opcode::FindSetRightBit,
            0x83 => Opcode::DerefOf,
            0x84 => Opcode::ConcatRes,
            0x85 => Opcode::Mod,
            0x86 => Opcode::Notify,
            0x87 => Opcode::SizeOf,
            0x88 => Opcode::Index,
            0x89 => Opcode::Match,
            0x8a => Opcode::CreateDWordField,
            0x8b => Opcode::CreateWordField,
            0x8c => Opcode::CreateByteField,
            0x8d => Opcode::CreateBitField,
            0x8e => Opcode::ObjectType,
            0x8f => Opcode::CreateQWordField,
            0x90 => Opcode::LAnd,
            0x91 => Opcode::LOr,
            /*
             * `0x92` is a bit strange. It can be an opcode in its own right (`LNotOp`), but when
             * followed by `0x93..=0x95`, it instead serves as a negating prefix to encode
             * `LNotEqualOp`, `LLessEqualOp`, and `LGreaterEqualOp`.
             */
            0x92 => match self.peek() {
                Ok(0x93) => {
                    self.current_block.pc += 1;
                    Opcode::LNotEqual
                }
                Ok(0x94) => {
                    self.current_block.pc += 1;
                    Opcode::LLessEqual
                }
                Ok(0x95) => {
                    self.current_block.pc += 1;
                    Opcode::LGreaterEqual
                }
                _ => Opcode::LNot,
            },
            0x93 => Opcode::LEqual,
            0x94 => Opcode::LGreater,
            0x95 => Opcode::LLess,
            0x96 => Opcode::ToBuffer,
            0x97 => Opcode::ToDecimalString,
            0x98 => Opcode::ToHexString,
            0x99 => Opcode::ToInteger,
            0x9c => Opcode::ToString,
            0x9d => Opcode::CopyObject,
            0x9e => Opcode::Mid,
            0x9f => Opcode::Continue,
            0xa0 => Opcode::If,
            0xa1 => Opcode::Else,
            0xa2 => Opcode::While,
            0xa3 => Opcode::Noop,
            0xa4 => Opcode::Return,
            0xa5 => Opcode::Break,
            0xcc => Opcode::Breakpoint,
            0xff => Opcode::Ones,

            _ => Err(AmlError::IllegalOpcode(opcode))?,
        })
    }

    fn pkglength(&mut self) -> Result<usize, AmlError> {
        let lead_byte = self.next()?;
        let byte_count = lead_byte.get_bits(6..8);

        if byte_count == 0 {
            Ok(lead_byte.get_bits(0..6) as usize)
        } else {
            let mut length = lead_byte.get_bits(0..4) as usize;
            for i in 0..byte_count {
                length |= (self.next()? as usize) << (4 + i * 8);
            }
            Ok(length)
        }
    }

    fn namestring(&mut self) -> Result<AmlName, AmlError> {
        use namespace::{NameComponent, NameSeg};

        /*
         * The NameString grammar is actually a little finicky and annoying.
         *
         * NameString := <RootChar NamePath> | <PrefixPath NamePath>
         * PrefixPath := Nothing | <'^' PrefixPath>
         * NamePath := NameSeg | DualNamePath | MultiNamePath | NullName
         * DualNamePath := DualNamePrefix NameSeg NameSeg
         * MultiNamePath := MultiNamePrefix SegCount NameSeg(SegCount)
         */
        const NULL_NAME: u8 = 0x00;
        const DUAL_NAME_PREFIX: u8 = 0x2e;
        const MULTI_NAME_PREFIX: u8 = 0x2f;

        let mut components = vec![];

        match self.peek()? {
            b'\\' => {
                self.next()?;
                components.push(NameComponent::Root);
            }
            b'^' => {
                components.push(NameComponent::Prefix);
                self.next()?;
                while self.peek()? == b'^' {
                    self.next()?;
                    components.push(NameComponent::Prefix);
                }
            }
            _ => (),
        }

        let next = self.next()?;
        match next {
            NULL_NAME => {}
            DUAL_NAME_PREFIX => {
                for _ in 0..2 {
                    let name_seg = [self.next()?, self.next()?, self.next()?, self.next()?];
                    components.push(NameComponent::Segment(NameSeg::from_bytes(name_seg)?));
                }
            }
            MULTI_NAME_PREFIX => {
                let count = self.next()?;
                for _ in 0..count {
                    let name_seg = [self.next()?, self.next()?, self.next()?, self.next()?];
                    components.push(NameComponent::Segment(NameSeg::from_bytes(name_seg)?));
                }
            }
            first_char => {
                if !namespace::is_lead_name_char(first_char) {
                    self.current_block.pc -= 1;
                }
                let name_seg = [first_char, self.next()?, self.next()?, self.next()?];
                components.push(namespace::NameComponent::Segment(namespace::NameSeg::from_bytes(name_seg)?));
            }
        }

        Ok(AmlName::from_components(components))
    }

    fn next(&mut self) -> Result<u8, AmlError> {
        if self.current_block.pc >= self.current_block.end {
            return Err(AmlError::RunOutOfStream);
        }

        let byte = self.current_block.stream()[self.current_block.pc];
        self.current_block.pc += 1;

        Ok(byte)
    }

    fn next_u16(&mut self) -> Result<u16, AmlError> {
        Ok(u16::from_le_bytes([self.next()?, self.next()?]))
    }

    fn next_u32(&mut self) -> Result<u32, AmlError> {
        Ok(u32::from_le_bytes([self.next()?, self.next()?, self.next()?, self.next()?]))
    }

    fn next_u64(&mut self) -> Result<u64, AmlError> {
        Ok(u64::from_le_bytes([
            self.next()?,
            self.next()?,
            self.next()?,
            self.next()?,
            self.next()?,
            self.next()?,
            self.next()?,
            self.next()?,
        ]))
    }

    fn peek(&self) -> Result<u8, AmlError> {
        if self.current_block.pc >= self.current_block.end {
            return Err(AmlError::RunOutOfStream);
        }

        Ok(self.current_block.stream()[self.current_block.pc])
    }

    fn expecting_match_opcode(&self) -> bool {
        let resolve_behaviour = self.in_flight.last().map(|op| op.resolve_behaviour());
        resolve_behaviour.is_some_and(|rb| matches!(rb, ResolveBehaviour::MatchOpcode))
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Opcode {
    Zero,
    One,
    MatchOp(MatchOp),
    Alias,
    Name,
    BytePrefix,
    WordPrefix,
    DWordPrefix,
    StringPrefix,
    QWordPrefix,
    Scope,
    Buffer,
    Package,
    VarPackage,
    Method,
    External,
    DualNamePrefix,
    MultiNamePrefix,
    Digit(u8),
    NameChar(u8),
    Mutex,
    Event,
    CondRefOf,
    CreateField,
    LoadTable,
    Load,
    Stall,
    Sleep,
    Acquire,
    Signal,
    Wait,
    Reset,
    Release,
    FromBCD,
    ToBCD,
    Revision,
    Debug,
    Fatal,
    Timer,
    OpRegion,
    Field,
    Device,
    Processor,
    PowerRes,
    ThermalZone,
    IndexField,
    BankField,
    DataRegion,
    RootChar,
    ParentPrefixChar,
    Local(u8),
    Arg(u8),
    Store,
    RefOf,
    Add,
    Concat,
    Subtract,
    Increment,
    Decrement,
    Multiply,
    Divide,
    ShiftLeft,
    ShiftRight,
    And,
    Nand,
    Or,
    Nor,
    Xor,
    Not,
    FindSetLeftBit,
    FindSetRightBit,
    DerefOf,
    ConcatRes,
    Mod,
    Notify,
    SizeOf,
    Index,
    Match,
    CreateDWordField,
    CreateWordField,
    CreateByteField,
    CreateBitField,
    ObjectType,
    CreateQWordField,
    LAnd,
    LOr,
    LNot,
    LNotEqual,
    LLessEqual,
    LGreaterEqual,
    LEqual,
    LGreater,
    LLess,
    ToBuffer,
    ToDecimalString,
    ToHexString,
    ToInteger,
    ToString,
    CopyObject,
    Mid,
    Continue,
    If,
    Else,
    While,
    Noop,
    Return,
    Break,
    Breakpoint,
    Ones,

    /*
     * Internal opcodes are not produced from the bytecode, but are used to track special in-flight
     * ops etc.
     */
    InternalMethodCall,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Operation {
    Mid,
    SizeOf,
    Acquire,
    Release,
    ConvertToBuffer,

    ToBuffer,
    ToInteger,
    ToString,
    ToDecOrHexString,

    ReadBufferField,
    WriteBufferField,
    LogicalOp,

    Store,

    ResetEvent,
    SignalEvent,
    WaitEvent,
}

#[derive(Clone, PartialEq, Debug)]
#[non_exhaustive]
pub enum AmlError {
    /// An existing read or write guard conflicts with access to shared AML storage.
    BorrowConflict,
    RunOutOfStream,
    IllegalOpcode(u16),
    InvalidFieldFlags,

    InvalidName(Option<AmlName>),

    InvalidNameSeg([u8; 4]),
    InvalidNormalizedName(AmlName),
    /// An absolute name was required, but a relative one was supplied.
    NameNotAbsolute(AmlName),
    /// A name in a package resolved to another unresolved name too many times, probably because
    /// the names form a cycle.
    NameResolutionLoop,
    RootHasNoParent,
    EmptyNamesAreInvalid,
    LevelDoesNotExist(AmlName),
    NameCollision(AmlName),
    ObjectDoesNotExist(AmlName),

    NoCurrentOp,
    ElseFoundWithoutCorrespondingIf,
    ContinueOutsideOfWhile,
    BreakOutsideOfWhile,

    MethodArgCountIncorrect,

    InvalidOperationOnObject {
        op: Operation,
        typ: ObjectType,
    },
    IndexOutOfBounds,
    ObjectNotOfExpectedType {
        expected: ObjectType,
        got: ObjectType,
    },
    InvalidImplicitCast {
        from: ObjectType,
        to: ObjectType,
    },
    StoreToInvalidReferenceType,

    /// The host does not allow this access.
    Refused(RegionSpace),
    /// An access outside the region that the table declared.
    OutsideRegion,
    /// A limit of the host or of this library.
    TooMuch(Limit),
    /// The table does not follow the grammar.
    Malformed,

    /// An OEM-defined fatal error has occured. The specification states a host should log this
    /// fatal error and then shutdown in a timely fashion.
    FatalErrorEncountered,

    /// This is emitted to signal that the library does not support the requested behaviour. This
    /// should eventually never be emitted.
    LibUnimplemented,

    /// An internal interpreter error has occured, and the interpreter has been left in an unknown
    /// state. More information may be given in the contained value.
    InternalError(String),

    /// The maximum stack depths of method calls [`MAX_STACK_DEPTH`] has been reached, so the method
    /// call has been aborted.
    MethodStackExceeded,

    /// A `Divide` or `Mod` by zero.
    DivideByZero,

    /// The provided argument to the current operation is invalid.
    ///
    /// For example, trying to pass an object as the Operation parameter in a Match expression is
    /// invalid.
    InvalidArgType,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limit {
    Steps,
    Time,
    Sleep,
    Size,
    FirmwareLock,
}

fn object_size(bytes: usize) -> Result<usize, AmlError> {
    if bytes <= MAX_OBJECT { Ok(bytes) } else { Err(AmlError::TooMuch(Limit::Size)) }
}

fn package_size(elements: usize) -> Result<usize, AmlError> {
    if elements <= MAX_ELEMENTS { Ok(elements) } else { Err(AmlError::TooMuch(Limit::Size)) }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum IntegerSize {
    FourBytes = 4,
    EightBytes = 8,
}

impl IntegerSize {
    pub fn from_revision(revision: u8) -> IntegerSize {
        if revision >= 2 { IntegerSize::EightBytes } else { IntegerSize::FourBytes }
    }
}

#[cfg(test)]
mod borrow_tests {
    use super::*;
    use alloc::{boxed::Box, rc::Rc};
    use core::cell::RefCell;

    type Action = Box<dyn Fn() -> Result<(), AmlError>>;
    struct Reenter {
        action: RefCell<Option<Action>>,
    }
    impl Handler for Reenter {
        fn step(&self) -> Result<(), AmlError> {
            let action = self.action.borrow_mut().take();
            if let Some(action) = action {
                action()?;
            }
            Ok(())
        }
        fn read(&self, space: RegionSpace, _: u64, _: u8) -> Result<u64, AmlError> {
            Err(AmlError::Refused(space))
        }
        fn write(&self, space: RegionSpace, _: u64, _: u8, _: u64) -> Result<(), AmlError> {
            Err(AmlError::Refused(space))
        }
        fn nanos_since_boot(&self) -> u64 {
            0
        }
        fn stall(&self, _: u64) -> Result<(), AmlError> {
            Ok(())
        }
        fn sleep(&self, _: u64) -> Result<(), AmlError> {
            Ok(())
        }
        fn lock_firmware(&self, _: bool) -> Result<(), AmlError> {
            Ok(())
        }
    }

    #[test]
    fn bounded_copy_step_reentry_propagates_conflict_without_mutation_or_lock_panic() {
        let interpreter = Rc::new(Interpreter::new(Reenter { action: RefCell::new(None) }, 2));
        let value = Object::Buffer(vec![3, 4]).wrap();
        let weak = Rc::downgrade(&interpreter);
        let target = Object::Reference { kind: ReferenceKind::Named, inner: value.clone() }.wrap();
        *interpreter.handler.action.borrow_mut() = Some(Box::new(move || {
            weak.upgrade().unwrap().do_store(target.clone(), Object::Integer(9).wrap()).map(|_| ())
        }));
        let result = interpreter.copy_of(&value.try_read().unwrap());
        assert!(matches!(result, Err(AmlError::BorrowConflict)));
        assert_eq!(value.try_read().unwrap().as_buffer().unwrap(), &[3, 4]);
        let target = Object::Reference { kind: ReferenceKind::Named, inner: value.clone() }.wrap();
        interpreter.do_copy_object(target, Object::Integer(9).wrap()).unwrap();
        assert_eq!(value.as_integer().unwrap(), 9);
    }

    #[test]
    fn self_store_and_overlapping_buffer_fields_read_before_exclusive_mutation() {
        let interpreter = Interpreter::new(Reenter { action: RefCell::new(None) }, 2);
        let buffer = Object::Buffer(vec![3, 4]).wrap();
        let target = Object::Reference { kind: ReferenceKind::Named, inner: buffer.clone() }.wrap();
        interpreter.do_store(target.clone(), buffer.clone()).unwrap();
        interpreter.do_copy_object(target, buffer.clone()).unwrap();
        assert_eq!(buffer.try_read().unwrap().as_buffer().unwrap(), &[3, 4]);
        let field = Object::BufferField { buffer: buffer.clone(), offset: 8, length: 8 }.wrap();
        let target = Object::Reference { kind: ReferenceKind::Named, inner: field }.wrap();
        interpreter.do_store(target, buffer.clone()).unwrap();
        assert_eq!(buffer.try_read().unwrap().as_buffer().unwrap(), &[3, 3]);
    }

    #[test]
    fn table_borrow_conflicts_are_fatal_and_method_cleanup_keeps_prior_objects() {
        let interpreter = Interpreter::new(Reenter { action: RefCell::new(None) }, 2);
        let value = Object::Integer(3).wrap();
        interpreter.namespace.lock().insert("\\FLAG".parse().unwrap(), value.clone()).unwrap();
        // Store(One,FLAG), followed by Name(LATE,One): conflict must not be skipped.
        let table = b"\x70\x01FLAG\x08LATE\x01";
        let guard = value.try_read().unwrap();
        assert!(matches!(interpreter.load_table(table), Err(AmlError::BorrowConflict)));
        assert!(interpreter.namespace.lock().get("\\LATE".parse().unwrap()).is_err());
        assert_eq!(guard.as_integer().unwrap(), 3);
        // Method body creates TMP0 before the conflicting Store. Error cleanup removes TMP0 only.
        let method = Object::Method {
            code: Arc::from(b"\x08TMP0\x01\x70\x01FLAG".as_slice()),
            flags: MethodFlags(0),
            scope: "\\METH".parse().unwrap(),
        }
        .wrap();
        interpreter.namespace.lock().insert("\\METH".parse().unwrap(), method).unwrap();
        assert!(matches!(interpreter.evaluate("\\METH".parse().unwrap(), vec![]), Err(AmlError::BorrowConflict)));
        assert!(interpreter.namespace.lock().get("\\METH.TMP0".parse().unwrap()).is_err());
        assert_eq!(guard.as_integer().unwrap(), 3);
        drop(guard);
        interpreter.evaluate("\\METH".parse().unwrap(), vec![]).unwrap();
        assert_eq!(value.as_integer().unwrap(), 1);
        assert!(interpreter.namespace.lock().get("\\METH.TMP0".parse().unwrap()).is_err());
    }
}
