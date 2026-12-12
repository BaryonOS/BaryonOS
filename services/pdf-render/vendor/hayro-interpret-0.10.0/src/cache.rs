use crate::prelude::*;
use crate::util::hash128;
use hayro_syntax::object::{Array, Dict, MaybeRef, Name, Null, ObjRef, Object, Stream};
use hayro_syntax::page::Resources;
use kurbo::{Affine, Rect};
use crate::sync::{FxHashMap, MaybeSendSync};
#[cfg(not(feature = "std"))]
use alloc::collections::btree_map::Entry;
#[cfg(not(feature = "std"))]
use alloc::rc::Rc as Arc;
use core::any::Any;
#[cfg(not(feature = "std"))]
use core::cell::RefCell as Mutex;
#[cfg(feature = "std")]
use std::collections::hash_map::Entry;
#[cfg(feature = "std")]
use std::sync::{Arc, Mutex};

// Fork (no_std): without std the cache is single-threaded, as in hayro-syntax.
#[cfg(feature = "std")]
type CacheValue = Box<dyn Any + Send + Sync>;
#[cfg(not(feature = "std"))]
type CacheValue = Box<dyn Any>;
type CacheMap = FxHashMap<u128, Option<CacheValue>>;
#[derive(Clone)]
pub(crate) struct Cache(Arc<Mutex<CacheMap>>);

impl Default for Cache {
    fn default() -> Self {
        Self::new()
    }
}

impl Cache {
    pub(crate) fn new() -> Self {
        Self(Arc::new(Mutex::new(FxHashMap::default())))
    }

    #[cfg(feature = "std")]
    fn lock(&self) -> std::sync::MutexGuard<'_, CacheMap> {
        self.0.lock().unwrap()
    }

    #[cfg(not(feature = "std"))]
    fn lock(&self) -> core::cell::RefMut<'_, CacheMap> {
        self.0.borrow_mut()
    }

    pub(crate) fn get_or_insert_with<T: Clone + MaybeSendSync + 'static>(
        &self,
        id: u128,
        f: impl FnOnce() -> Option<T>,
    ) -> Option<T> {
        let mut locked = self.lock();

        // `get_or_insert_with` would deadlock if the closure accesses the cache.
        match locked.entry(id) {
            Entry::Occupied(o) => o
                .get()
                .as_ref()
                .and_then(|val| val.downcast_ref::<T>().cloned()),
            Entry::Vacant(_) => {
                drop(locked);
                let val = f();
                self.lock()
                    .insert(id, val.clone().map(|val| Box::new(val) as CacheValue));

                val
            }
        }
    }
}

/// A trait for objects that can generate a unique cache key.
pub trait CacheKey {
    /// Returns the cache key for this object.
    fn cache_key(&self) -> u128;
}

impl<T: CacheKey, U: CacheKey> CacheKey for (T, U) {
    fn cache_key(&self) -> u128 {
        hash128(&(self.0.cache_key(), self.1.cache_key()))
    }
}

impl CacheKey for Dict<'_> {
    fn cache_key(&self) -> u128 {
        hash128(self.data())
    }
}

impl CacheKey for Stream<'_> {
    fn cache_key(&self) -> u128 {
        match self.dict().obj_id() {
            Some(obj_id) => hash128(&obj_id),
            None => hash128(&(self.dict().data(), self.raw_data().as_ref())),
        }
    }
}

impl CacheKey for Resources<'_> {
    fn cache_key(&self) -> u128 {
        hash128(
            &[
                &self.ext_g_states,
                &self.fonts,
                &self.properties,
                &self.color_spaces,
                &self.x_objects,
                &self.patterns,
                &self.shadings,
            ]
            .map(Dict::cache_key),
        )
    }
}

impl CacheKey for Null {
    fn cache_key(&self) -> u128 {
        hash128(self)
    }
}

impl CacheKey for bool {
    fn cache_key(&self) -> u128 {
        hash128(self)
    }
}

impl CacheKey for hayro_syntax::object::Number {
    fn cache_key(&self) -> u128 {
        hash128(&self.as_f64().to_bits())
    }
}

impl CacheKey for hayro_syntax::object::String<'_> {
    fn cache_key(&self) -> u128 {
        hash128(self.as_ref())
    }
}

impl CacheKey for Name<'_> {
    fn cache_key(&self) -> u128 {
        hash128(self)
    }
}

impl CacheKey for Array<'_> {
    fn cache_key(&self) -> u128 {
        hash128(self.data())
    }
}

impl CacheKey for Object<'_> {
    fn cache_key(&self) -> u128 {
        match self {
            Object::Null(n) => n.cache_key(),
            Object::Boolean(b) => b.cache_key(),
            Object::Number(n) => n.cache_key(),
            Object::String(s) => s.cache_key(),
            Object::Name(n) => n.cache_key(),
            Object::Dict(d) => d.cache_key(),
            Object::Array(a) => a.cache_key(),
            Object::Stream(s) => s.cache_key(),
        }
    }
}

impl CacheKey for ObjRef {
    fn cache_key(&self) -> u128 {
        hash128(self)
    }
}

impl<T: CacheKey> CacheKey for MaybeRef<T> {
    fn cache_key(&self) -> u128 {
        match self {
            Self::Ref(r) => r.cache_key(),
            Self::NotRef(o) => o.cache_key(),
        }
    }
}

impl CacheKey for Affine {
    fn cache_key(&self) -> u128 {
        let c = self.as_coeffs();
        hash128(&[
            c[0].to_bits(),
            c[1].to_bits(),
            c[2].to_bits(),
            c[3].to_bits(),
            c[4].to_bits(),
            c[5].to_bits(),
        ])
    }
}

impl CacheKey for Rect {
    fn cache_key(&self) -> u128 {
        hash128(&[
            self.x0.to_bits(),
            self.y0.to_bits(),
            self.x1.to_bits(),
            self.y1.to_bits(),
        ])
    }
}

impl CacheKey for u128 {
    fn cache_key(&self) -> u128 {
        hash128(self)
    }
}

// Fork (no_std): the cache is `Rc<RefCell<_>>` without std, so a closure that
// re-enters the cache must not hit a second borrow.
#[cfg(test)]
mod fork_tests {
    use super::Cache;
    use core::cell::Cell;

    #[test]
    fn a_reentrant_closure_and_cached_results_do_not_rerun() {
        let cache = Cache::new();
        let calls = Cell::new(0);
        let outer = cache.get_or_insert_with(1, || {
            calls.set(calls.get() + 1);
            cache.get_or_insert_with(2, || Some(7_u32)).map(|v| v + 1)
        });
        assert_eq!(outer, Some(8));
        let again = cache.get_or_insert_with(1, || {
            calls.set(calls.get() + 1);
            Some(0_u32)
        });
        assert_eq!(again, Some(8));
        assert_eq!(calls.get(), 1);
        // A miss is cached too.
        assert_eq!(cache.get_or_insert_with::<u32>(3, || None), None);
        assert_eq!(cache.get_or_insert_with(3, || Some(5_u32)), None);
    }
}
