# Vec in std::vec - Rust Documentation

## Overview

`Vec<T>` is a contiguous growable array type, short for "vector". It's one of Rust's most fundamental collection types.

### Definition
```rust
pub struct Vec<T, A = Global>
where
    A: Allocator,
{ /* private fields */ }
```

The struct is generic over:
- `T`: The element type
- `A`: The allocator (defaults to `Global`)

## Key Guarantees

Vec makes fundamental guarantees about its design:

- **Memory Layout**: Always a (pointer, capacity, length) triplet
- **Heap Allocation**: If allocated, memory is on the heap and contiguous
- **Null Pointer Optimization**: The pointer will never be null
- **No Small String Optimization**: Elements are always heap-allocated if capacity > 0
- **No Automatic Shrinking**: Empty vectors don't automatically deallocate
- **Accurate Capacity**: The reported capacity is completely accurate

## Common Methods

### Construction
```rust
pub const fn new() -> Vec<T>
pub fn with_capacity(capacity: usize) -> Vec<T>
pub fn from_fn<F>(length: usize, f: F) -> Vec<T> where F: FnMut(usize) -> T
```

### Raw Parts
```rust
pub unsafe fn from_raw_parts(ptr: *mut T, length: usize, capacity: usize) -> Vec<T>
pub fn into_raw_parts(self) -> (*mut T, usize, usize)
```

### Adding Elements
```rust
pub fn push(&mut self, value: T)
pub fn push_mut(&mut self, value: T) -> &mut T
pub fn extend_from_slice(&mut self, other: &[T]) where T: Clone
```

### Removing Elements
```rust
pub fn pop(&mut self) -> Option<T>
pub fn remove(&mut self, index: usize) -> T
pub fn truncate(&mut self, len: usize)
pub fn clear(&mut self)
pub fn drain<R>(&mut self, range: R) -> Drain<'_, T, A>
```

### Capacity Management
```rust
pub const fn capacity(&self) -> usize
pub fn reserve(&mut self, additional: usize)
pub fn reserve_exact(&mut self, additional: usize)
pub fn shrink_to_fit(&mut self)
pub fn shrink_to(&mut self, min_capacity: usize)
```

### Conversion
```rust
pub fn into_boxed_slice(self) -> Box<[T], A>
pub const fn as_slice(&self) -> &[T]
pub fn as_mut_slice(&mut self) -> &mut [T]
pub const fn as_ptr(&self) -> *const T
pub fn as_mut_ptr(&mut self) -> *mut T
```

## Examples

### Basic Usage
```rust
let mut vec = Vec::new();
vec.push(1);
vec.push(2);

assert_eq!(vec.len(), 2);
assert_eq!(vec[0], 1);
assert_eq!(vec.pop(), Some(2));

vec[0] = 7;
vec.extend([1, 2, 3]);
assert_eq!(vec, [7, 1, 2, 3]);
```

### Using vec! Macro
```rust
let mut vec1 = vec![1, 2, 3];
vec1.push(4);
let vec2 = Vec::from([1, 2, 3, 4]);
assert_eq!(vec1, vec2);
```

### Initialization with Capacity
```rust
let vec = vec![0; 5];
assert_eq!(vec, [0, 0, 0, 0, 0]);
```

### Using as a Stack
```rust
let mut stack = Vec::new();
stack.push(1);
stack.push(2);
stack.push(3);

while let Some(top) = stack.pop() {
    println!("{top}"); // Prints 3, 2, 1
}
```

## Indexing and Slicing

### Indexing
```rust
let v = vec![0, 2, 4, 6];
println!("{}", v[1]); // Prints '2'
// Note: Panics if index is out of bounds
```

### Safe Access
```rust
// Use get and get_mut for safe access
if let Some(third) = v.get(2) {
    println!("The third element is {}", third);
}
```

### Slicing
```rust
fn read_slice(slice: &[usize]) {
    // ...
}

let v = vec![0, 1];
read_slice(&v);

let u: &[usize] = &v;
let u: &[_] = &v;
```

## Capacity and Reallocation

- **Capacity**: Amount of space allocated for future elements
- **Length**: Number of actual elements in the vector

When `length == capacity` and you push an element, the vector reallocates and copies all elements to a larger allocation.

Example:
```rust
let mut vec = Vec::with_capacity(10);
assert_eq!(vec.len(), 0);
assert!(vec.capacity() >= 10);

for i in 0..10 {
    vec.push(i); // No reallocation
}

vec.push(11); // Reallocation occurs here
```

## Memory Layout Visualization

For a vector containing 'a' and 'b' with capacity 4:

```
       ptr      len  capacity
    +--------+--------+--------+
    | 0x0123 |      2 |      4 |
    +--------+--------+--------+
         |
         v
Heap +--------+--------+--------+--------+
     |    'a' |    'b' | uninit | uninit |
     +--------+--------+--------+--------+
```

## Trait Implementations

Vec implements many important traits:
- **Deref/DerefMut**: Coerces to `&[T]` and `&mut [T]`
- **Clone**: Creates a deep copy
- **Debug**: Formats for debugging
- **Default**: Creates an empty vector
- **Drop**: Properly deallocates memory
- **Extend**: Adds multiple elements
- **FromIterator**: Creates from an iterator
- **Index/IndexMut**: Enables indexing syntax
- **IntoIterator**: Enables for-loop iteration
- **PartialEq/Eq/Ord**: Enables comparisons