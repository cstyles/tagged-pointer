use std::borrow::Borrow;
use std::fmt::{Debug, Display};
use std::hash::Hash;
use std::marker::PhantomData;
use std::num::NonZero;
use std::ops::Deref;
use std::ptr::NonNull;

/// A tagged pointer to some type. When the tag bit is _unset_, the `Pointer`'s `Display` impl will
/// match that of the pointed-to type. When the tag bit is _set_, the `Pointer`'s `Display` impl
/// will switch at runtime to the `Debug` impl of the pointed-to type.
pub struct Pointer<'a, T: ?Sized> {
    ptr: NonNull<T>,
    _lifetime: PhantomData<&'a ()>,
}

// Manual impl because the derive macro implicitly requires T: Copy
impl<T: ?Sized> Copy for Pointer<'_, T> {}

// Manual impl because the derive macro implicitly requires T: Clone
impl<T: ?Sized> Clone for Pointer<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}

// Manually implement these because `NonNull` is neither `Send` nor `Sync`.
unsafe impl<T: ?Sized + Send> Send for Pointer<'_, T> {}
unsafe impl<T: ?Sized + Sync> Sync for Pointer<'_, T> {}

impl<T: Hash + ?Sized> Hash for Pointer<'_, T> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.as_ref().hash(state)
    }
}

impl<T: PartialEq + ?Sized> PartialEq for Pointer<'_, T> {
    fn eq(&self, other: &Self) -> bool {
        self.as_ref() == other.as_ref()
    }
}

impl<T: Eq + ?Sized> Eq for Pointer<'_, T> {}

const TAG: usize = 0b1 << (usize::BITS - 1); // 0xc000... or b1000...
const MASK: usize = !TAG; // 0x7fff... or b0111...

fn tag_ptr<T: ?Sized>(ptr: NonNull<T>) -> NonNull<T> {
    ptr.map_addr(|i| i | TAG)
}

fn clear_tag<T: ?Sized>(ptr: NonNull<T>) -> NonNull<T> {
    ptr.map_addr(|i| {
        let int = i.get() & MASK;
        // SAFETY: Only the top bit is cleared. All other bits are the same as the original pointer
        // which must be non null. Thus int can't be zero.
        unsafe { NonZero::new_unchecked(int) }
    })
}

impl<'a, T: ?Sized> Pointer<'a, T> {
    fn is_tagged(&self) -> bool {
        self.ptr.addr().get() & TAG != 0
    }

    pub fn tag(&mut self) {
        self.ptr = tag_ptr(self.ptr);
    }

    pub fn untag(&mut self) {
        self.ptr = clear_tag(self.ptr);
    }

    const fn from_ref(value: &'a T) -> Self {
        Self {
            ptr: NonNull::from_ref(value),
            _lifetime: PhantomData,
        }
    }
}

// Specialized constructor to avoid pointer chasing from accidentally creating a `Pointer<&str>` or
// a `Pointer<String>`.
impl<'a> Pointer<'a, str> {
    pub const fn from_str(string: &'a str) -> Self {
        Self {
            ptr: NonNull::from_ref(string),
            _lifetime: PhantomData,
        }
    }
}

impl<'a, T: ?Sized> From<&'a T> for Pointer<'a, T> {
    fn from(value: &'a T) -> Self {
        Self::from_ref(value)
    }
}

impl<T: ?Sized> AsRef<T> for Pointer<'_, T> {
    fn as_ref(&self) -> &T {
        self
    }
}

impl<T: ?Sized> Borrow<T> for Pointer<'_, T> {
    fn borrow(&self) -> &T {
        self
    }
}

impl<T: ?Sized> Deref for Pointer<'_, T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        let ptr = clear_tag(self.ptr);

        // SAFETY: ptr is the original pointer from the reference from which the Pointer was
        // constructed.
        unsafe { ptr.as_ref() }
    }
}

impl<'a, T> Display for Pointer<'a, T>
where
    T: Debug + Display + ?Sized,
{
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.is_tagged() {
            true => Debug::fmt(self.as_ref(), f),
            false => Display::fmt(self.as_ref(), f),
        }
    }
}

impl<'a, T> Debug for Pointer<'a, T>
where
    T: Debug + ?Sized,
{
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        Debug::fmt(self.as_ref(), f)
    }
}

#[cfg(test)]
mod tests {
    use super::Pointer;

    const DISPLAY: &str = "hello";
    const DEBUG: &str = r#""hello""#;

    #[test]
    fn it_works() {
        let string = String::from(DISPLAY);
        let mut ptr = Pointer::from_ref(string.as_str());

        assert_eq!(DISPLAY, format!("{ptr}"));

        ptr.tag();
        assert_eq!(DEBUG, format!("{ptr}"));

        ptr.untag();
        assert_eq!(DISPLAY, format!("{ptr}"));
    }

    #[test]
    fn as_ref() {
        let string = String::from(DISPLAY);
        let ptr = Pointer::from_str(&string);
        let my_ref: &str = ptr.as_ref();
        assert_eq!(DISPLAY, my_ref);
    }

    #[test]
    fn partial_eq() {
        let float = 42.123f64;
        let ptr1 = Pointer::from_ref(&float);
        let ptr2 = Pointer::from_ref(&float);

        assert_eq!(ptr1, ptr2);
    }

    #[test]
    fn hash() {
        let mut set = std::collections::HashSet::new();

        let mut ptr1 = Pointer::from_str(DISPLAY);
        set.insert(ptr1);
        assert_eq!(set.len(), 1);
        assert!(set.contains(&ptr1));

        // Same string but a different Pointer value
        let ptr2 = Pointer::from_str(DISPLAY);
        set.insert(ptr2);
        assert_eq!(set.len(), 1); // still 1
        assert!(set.contains(&ptr2));

        // Different string (debug)
        let ptr3 = Pointer::from_str(DEBUG);
        set.insert(ptr3);
        assert_eq!(set.len(), 2);
        assert!(set.contains(&ptr3));

        // Different string (debug) via tagging the original Pointer value
        ptr1.tag();
        set.insert(ptr1);
        assert_eq!(set.len(), 2); // still 2
        assert!(set.contains(&ptr1));
    }

    #[test]
    fn size() {
        assert_eq!(std::mem::size_of::<Pointer<'_, str>>(), 16);

        assert_eq!(std::mem::size_of::<Pointer<'_, &str>>(), 8);
        assert_eq!(std::mem::size_of::<Pointer<'_, Box<str>>>(), 8);
        assert_eq!(std::mem::size_of::<Pointer<'_, String>>(), 8);

        assert_eq!(std::mem::size_of_val(&Pointer::from_str("str")), 16);
        assert_eq!(std::mem::size_of_val(&Pointer::from_ref("str")), 16);
        assert_eq!(std::mem::size_of_val(&Pointer::from_ref(&"&str")), 8);
    }

    #[test]
    fn send() {
        let ptr1 = Pointer::from_str(DISPLAY);

        // Send ptr1 to a different thread (and back again).
        let ptr2 = std::thread::spawn(move || ptr1).join().unwrap();

        assert_eq!(ptr1, ptr2);
    }

    #[test]
    fn sync() {
        let ptr1 = Pointer::from_str(DISPLAY);

        // Share &ptr1 with a different thread.
        let &ptr2 = std::thread::scope(|s| s.spawn(|| &ptr1).join().unwrap());

        assert_eq!(ptr1, ptr2);
    }
}
