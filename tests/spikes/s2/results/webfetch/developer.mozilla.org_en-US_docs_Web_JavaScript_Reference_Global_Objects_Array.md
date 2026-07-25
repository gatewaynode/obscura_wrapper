# Array - JavaScript | MDN

## Overview

The **`Array`** object enables storing a collection of multiple items under a single variable name and provides methods for performing common array operations.

### Key Characteristics

- **Resizable**: JavaScript arrays can change size dynamically
- **Mixed data types**: Arrays can contain different data types
- **Not associative**: Elements must be accessed using nonnegative integers (not arbitrary strings)
- **Zero-indexed**: First element is at index 0
- **Shallow copies**: Array-copy operations create shallow copies, not deep copies

## Core Array Properties

### `length`
Reflects the number of elements in an array.

### Array Indices
- Array elements are accessed via nonnegative integers (or their string form)
- Invalid property names must use bracket notation: `arr[0]` not `arr.0`
- Indices `'2'` and `'02'` refer to different slots

### Relationship Between length and Numerical Properties

When setting a property with a valid array index outside current bounds, the `length` property automatically updates:

```javascript
const fruits = [];
fruits.push("banana", "apple", "peach");
console.log(fruits.length); // 3

fruits[5] = "mango";
console.log(fruits.length); // 6 (automatically updated)
console.log(Object.keys(fruits)); // ['0', '1', '2', '5']
```

Increasing `length` adds empty slots:

```javascript
fruits.length = 10;
console.log(fruits); // ['banana', 'apple', 'peach', empty x 2, 'mango', empty x 4]
```

Decreasing `length` deletes elements:

```javascript
fruits.length = 2;
console.log(Object.keys(fruits)); // ['0', '1']
```

## Array Methods and Empty Slots

Methods handle empty slots differently in sparse arrays:

**Methods with special treatment for empty slots** (skip empty slots):
- `concat()`, `copyWithin()`, `every()`, `filter()`, `flat()`, `flatMap()`, `forEach()`, `indexOf()`, `lastIndexOf()`, `map()`, `reduce()`, `reduceRight()`, `reverse()`, `slice()`, `some()`, `sort()`, `splice()`

**Methods treating empty slots as `undefined`**:
- `entries()`, `fill()`, `find()`, `findIndex()`, `findLast()`, `findLastIndex()`, `includes()`, `join()`, `keys()`, `toLocaleString()`, `toReversed()`, `toSorted()`, `toSpliced()`, `values()`, `with()`

```javascript
const colors = ["red", "yellow", "blue"];
colors[5] = "purple";

colors.forEach((item, index) => {
  console.log(`${index}: ${item}`);
});
// Output:
// 0: red
// 1: yellow
// 2: blue
// 5: purple

// Newer methods treat empty slots as undefined
const iterator = colors.keys();
for (const key of iterator) {
  console.log(`${key}: ${colors[key]}`);
}
// 0: red
// 1: yellow
// 2: blue
// 3: undefined
// 4: undefined
// 5: purple
```

## Mutating vs Non-Mutating Methods

### Mutating Methods and Their Non-Mutating Alternatives

| Mutating | Non-Mutating |
|----------|--------------|
| `copyWithin()` | No one-method alternative |
| `fill()` | No one-method alternative |
| `pop()` | `slice(0, -1)` |
| `push(v1, v2)` | `concat([v1, v2])` |
| `reverse()` | `toReversed()` |
| `shift()` | `slice(1)` |
| `sort()` | `toSorted()` |
| `splice()` | `toSpliced()` |
| `unshift(v1, v2)` | `toSpliced(0, 0, v1, v2)` |

Convert mutating to non-mutating using spread syntax or `slice()`:

```javascript
arr.copyWithin(0, 1, 2); // mutates arr
const arr2 = arr.slice().copyWithin(0, 1, 2); // does not mutate
const arr3 = [...arr].copyWithin(0, 1, 2); // does not mutate
```

### Shallow vs Deep Copy

All built-in copy operations create **shallow copies**:

```javascript
const fruits = ["Strawberry", "Mango"];

// Shallow copy (all these methods)
const fruitsCopy = [...fruits];
const fruitsCopy2 = Array.from(fruits);
const fruitsCopy3 = fruits.slice();
const fruitsCopy4 = fruits.concat();
```

For **deep copies**, use `JSON.parse()` and `JSON.stringify()` or `structuredClone()`:

```javascript
const fruitsDeepCopy = JSON.parse(JSON.stringify(fruits));
// or
const fruitsDeepCopy2 = structuredClone(fruits);
```

## Iterative Methods

Many array methods accept a callback function with the signature:

```javascript
method(callbackFn, thisArg)
```

The callback receives three arguments:
- `element`: The current element being processed
- `index`: The index of the current element
- `array`: The array being iterated

```javascript
const fruits = ["Apple", "Mango", "Cherry"];
fruits.forEach((item, index, array) => {
  console.log(item, index);
});
// Apple 0
// Mango 1
// Cherry 2
```

**Iterative methods**: `every()`, `filter()`, `find()`, `findIndex()`, `findLast()`, `findLastIndex()`, `flatMap()`, `forEach()`, `map()`, `some()`

Short-circuit methods that stop early: `every()`, `find()`, `findIndex()`, `findLast()`, `findLastIndex()`, `some()`

## Generic Array Methods

Array methods are generic and work on array-like objects (with `length` property and indexed elements):

```javascript
const arrayLike = {
  0: "a",
  1: "b",
  length: 2,
};
console.log(Array.prototype.join.call(arrayLike, "+")); // 'a+b'
```

The `length` property is converted to an integer and clamped between 0 and 2^53 - 1.

## Constructor

```javascript
Array() // Creates new Array
```

## Static Methods

- `Array.from()` - Creates array from iterable or array-like object
- `Array.fromAsync()` - Creates array from async iterable
- `Array.isArray()` - Returns true if argument is an array
- `Array.of()` - Creates array with variable number of arguments

## Instance Methods

### Accessing Elements
- `at()` - Returns element at index (supports negative indices)

### Modifying Arrays
- `concat()` - Returns new array joined with other arrays/values
- `copyWithin()` - Copies sequence within array
- `fill()` - Fills elements with static value
- `pop()` - Removes and returns last element
- `push()` - Adds elements to end
- `reverse()` - Reverses order (mutates)
- `shift()` - Removes and returns first element
- `slice()` - Extracts section and returns new array
- `splice()` - Adds/removes elements
- `unshift()` - Adds elements to beginning

### Searching
- `find()` - Returns first element satisfying test function
- `findIndex()` - Returns index of first element satisfying test
- `findLast()` - Returns last element satisfying test
- `findLastIndex()` - Returns index of last element satisfying test
- `includes()` - Determines if array contains value
- `indexOf()` - Returns index of element
- `lastIndexOf()` - Returns last index of element

### Transforming
- `filter()` - Returns new array with elements passing test
- `flat()` - Returns new array with subarrays concatenated
- `flatMap()` - Maps and flattens result
- `map()` - Returns new array with results of calling function
- `reduce()` - Reduces to single value (left to right)
- `reduceRight()` - Reduces to single value (right to left)

### Iterating
- `forEach()` - Calls function for each element
- `entries()` - Returns iterator of key/value pairs
- `keys()` - Returns iterator of keys
- `values()` - Returns iterator of values

### Testing
- `every()` - Tests if all elements pass test
- `some()` - Tests if any element passes test

### Converting
- `join()` - Joins elements into string
- `toString()` - Returns string representation
- `toLocaleString()` - Returns localized string

### Copying Methods (Non-mutating)
- `toReversed()` - Returns new reversed array
- `toSorted()` - Returns new sorted array
- `toSpliced()` - Returns new array with elements removed/replaced
- `with()` - Returns new array with element at index replaced

### Iteration
- `[Symbol.iterator]()` - Alias for `values()`

## Examples

### Create an Array

```javascript
// Array literal notation
const fruits = ["Apple", "Banana"];
console.log(fruits.length); // 2

// Array() constructor
const fruits2 = new Array("Apple", "Banana");
console.log(fruits2.length); // 2

// String.split()
const fruits3 = "Apple, Banana".split(", ");
console.log(fruits3.length); // 2
```

### Create String from Array

```javascript
const fruits = ["Apple", "Banana"];
const fruitsString = fruits.join(", ");
console.log(fruitsString); // "Apple, Banana"
```

### Access Array Item by Index

```javascript
const fruits = ["Apple", "Banana"];
fruits[0]; // Apple
fruits[1]; // Banana
fruits[fruits.length - 1]; // Banana
fruits[99]; // undefined
```

### Find Index of Item

```javascript
const fruits = ["Apple", "Banana"];
console.log(fruits.indexOf("Banana")); // 1
```

### Check if Array Contains Item

```javascript
const fruits = ["Apple", "Banana"];

fruits.includes("Banana"); // true
fruits.includes("Cherry"); // false

fruits.indexOf("Banana") !== -1; // true
fruits.indexOf("Cherry") !== -1; // false
```

### Append Item

```javascript
const fruits = ["Apple", "Banana"];
const newLength = fruits.push("Orange");
console.log(fruits); // ["Apple", "Banana", "Orange"]
console.log(newLength); // 3
```

### Remove Last Item

```javascript
const fruits = ["Apple", "Banana", "Orange"];
const removedItem = fruits.pop();
console.log(fruits); // ["Apple", "Banana"]
console.log(removedItem); // Orange
```

### Remove Multiple Items from End

```javascript
const fruits = ["Apple", "Banana", "Strawberry", "Mango", "Cherry"];
const removedItems = fruits.splice(-3);
console.log(fruits); // ["Apple", "Banana"]
console.log(removedItems); // ["Strawberry", "Mango", "Cherry"]
```

### Truncate Array

```javascript
const fruits = ["Apple", "Banana", "Strawberry", "Mango", "Cherry"];
const removedItems = fruits.splice(2);
console.log(fruits); // ["Apple", "Banana"]
console.log(removedItems); // ["Strawberry", "Mango", "Cherry"]
```

### Remove First Item

```javascript
const fruits = ["Apple", "Banana"];
const removedItem = fruits.shift();
console.log(fruits); // ["Banana"]
console.log(removedItem); // Apple
```

### Remove Multiple Items from Beginning

```javascript
const fruits = ["Apple", "Strawberry", "Cherry", "Banana", "Mango"];
const removedItems = fruits.splice(0, 3);
console.log(fruits); // ["Banana", "Mango"]
console.log(removedItems); // ["Apple", "Strawberry", "Cherry"]
```

### Add New First Item

```javascript
const fruits = ["Banana", "Mango"];
const newLength = fruits.unshift("Strawberry");
console.log(fruits); // ["Strawberry", "Banana", "Mango"]
console.log(newLength); // 3
```

### Remove Single Item by Index

```javascript
const fruits = ["Strawberry", "Banana", "Mango"];
const start = fruits.indexOf("Banana");
const removedItems = fruits.splice(start, 1);
console.log(fruits); // ["Strawberry", "Mango"]
console.log(removedItems); // ["Banana"]
```

### Remove Multiple Items by Index

```javascript
const fruits = ["Apple", "Banana", "Strawberry", "Mango"];
const removedItems = fruits.splice(1, 2);
console.log(fruits); // ["Apple", "Mango"]
console.log(removedItems); // ["Banana", "Strawberry"]
```

### Replace Multiple Items

```javascript
const fruits = ["Apple", "Banana", "Strawberry"];
const removedItems = fruits.splice(-2, 2, "Mango", "Cherry");
console.log(fruits); // ["Apple", "Mango", "Cherry"]
console.log(removedItems); // ["Banana", "Strawberry"]
```

### Iterate Over Array

```javascript
const fruits = ["Apple", "Mango", "Cherry"];
for (const fruit of fruits) {
  console.log(fruit);
}
// Apple
// Mango
// Cherry
```

### Call Function on Each Element

```javascript
const fruits = ["Apple", "Mango", "Cherry"];
fruits.forEach((item, index, array) => {
  console.log(item, index);
});
// Apple 0
// Mango 1
// Cherry 2
```

### Merge Multiple Arrays

```javascript
const fruits = ["Apple", "Banana", "Strawberry"];
const moreFruits = ["Mango", "Cherry"];
const combinedFruits = fruits.concat(moreFruits);
console.log(combinedFruits);
// ["Apple", "Banana", "Strawberry", "Mango", "Cherry"]

// Original arrays unchanged
console.log(fruits); // ["Apple", "Banana", "Strawberry"]
console.log(moreFruits); // ["Mango", "Cherry"]
```

### Copy an Array

```javascript
const fruits = ["Strawberry", "Mango"];

// Spread syntax
const fruitsCopy = [...fruits]; // ["Strawberry", "Mango"]

// Array.from()
const fruitsCopy2 = Array.from(fruits); // ["Strawberry", "Mango"]

// slice()
const fruitsCopy3 = fruits.slice(); // ["Strawberry", "Mango"]
```

**Note**: All built-in copy operations create shallow copies. For deep copies:

```javascript
const fruitsDeepCopy = JSON.parse(JSON.stringify(fruits));
// or
const fruitsDeepCopy2 = structuredClone(fruits);
```

Assignment doesn't create a copy—it creates a reference/alias:

```javascript
const fruits = ["Strawberry", "Mango"];
const fruitsAlias = fruits;
fruits === fruitsAlias; // true (same object)

fruits.unshift("Apple", "Banana");
console.log(fruits); // ['Apple', 'Banana', 'Strawberry', 'Mango']
console.log(fruitsAlias); // ['Apple', 'Banana', 'Strawberry', 'Mango']
```

### Two-Dimensional Array

```javascript
const board = [
  ["R", "N", "B", "Q", "K", "B", "N", "R"],
  ["P", "P", "P", "P", "P", "P", "P", "P"],
  [" ", " ", " ", " ", " ", " ", " ", " "],
  [" ", " ", " ", " ", " ", " ", " ", " "],
  [" ", " ", " ", " ", " ", " ", " ", " "],
  [" ", " ", " ", " ", " ", " ", " ", " "],
  ["p", "p", "p", "p", "p", "p", "p", "p"],
  ["r", "n", "b", "q", "k", "b", "n", "r"],
];

// Make move: King's Pawn forward 2
board[4][4] = board[6][4];
board[6][4] = " ";
```

### Using Array to Tabulate Values

```javascript
const values = [];
for (let x = 0; x < 10; x++) {
  values.push([2 ** x, 2 * x ** 2]);
}
console.table(values);
```

### Creating Array from RegExp Match

```javascript
const myRe = /d(b+)(d)/i;
const execResult = myRe.exec("cdbBdbsbz");

console.log(execResult.input); // 'cdbBdbsbz'
console.log(execResult.index); // 1
console.log(execResult); // [ "dbBd", "bB", "d" ]
```

## Mutating Initial Array in Iterative Methods

Iterative methods don't mutate the array they're called on, but the callback can mutate it. Only indices 0 to `arrayLength - 1` (where `arrayLength` is the initial length) are visited.

**Key principles**:
1. New elements added beyond initial length won't be visited
2. Changes to already-visited indices don't reinvoke the callback
3. Changes to unvisited indices are visible when reached
4. Removed elements aren't visited

```javascript
function testSideEffect(effect) {
  const arr = ["e1", "e2", "e3", "e4"];
  arr.forEach((elem, index, arr) => {
    console.log(`array: [${arr.join(", ")}], index: ${index}, elem: ${elem}`);
    effect(arr, index);
  });
}

// Modification to unvisited indexes is visible
testSideEffect((arr, index) => {
  if (index + 1 < arr.length) arr[index + 1] += "*";
});
// array: [e1, e2, e3, e4], index: 0, elem: e1
// array: [e1, e2*, e3, e4], index: 1, elem: e2*
// array: [e1, e2*, e3*, e4], index: 2, elem: e3*
// array: [e1, e2*, e3*, e4*], index: 3, elem: e4*

// Modification to already visited indexes doesn't change iteration
testSideEffect((arr, index) => {
  if (index > 0) arr[index - 1] += "*";
});
// array: [e1, e2, e3, e4], index: 0, elem: e1
// array: [e1, e2, e3, e4], index: 1, elem: e2
// array: [e1*, e2, e3, e4], index: 2, elem: e3
// array: [e1*, e2*, e3, e4], index: 3, elem: e4

// Inserting at unvisited indexes below length makes them visited
testSideEffect((arr, index) => {
  if (index === 1) arr.splice(2, 0, "new");
});
// array: [e1, e2, e3, e4], index: 0, elem: e1
// array: [e1, e2, e3, e4], index: 1, elem: e2
// array: [e1, e2, new, e3, e4], index: 2, elem: new
// array: [e1, e2, new, e3, e4], index: 3, elem: e3
// e4 not visited (now at index 4)

// Inserting beyond initial length doesn't add them to iteration
testSideEffect((arr) => arr.push("new"));
// array: [e1, e2, e3, e4], index: 0, elem: e1
// array: [e1, e2, e3, e4, new], index: 1, elem: e2
// array: [e1, e2, e3, e4, new, new], index: 2, elem: e3
// array: [e1, e2, e3, e4, new, new, new], index: 3, elem: e4
// Final array: [e1, e2, e3, e4, new, new, new, new]

// Deleting at unvisited indexes prevents their visit
testSideEffect((arr, index) => {
  if (index === 1) arr.splice(2, 1);
});
// array: [e1, e2, e3, e4], index: 0, elem: e1
// array: [e1, e2, e3, e4], index: 1, elem: e2
// array: [e1, e2, e4], index: 2, elem: e4
// Does not visit index 3
```

## Browser Compatibility

This feature is **Baseline Widely available** and has been available across browsers since July 2015. Some parts may have varying levels of support.

## See Also

- [Indexed collections](/en-US/docs/Web/JavaScript/Guide/Indexed_collections) guide
- [`TypedArray`](/en-US/docs/Web/JavaScript/Reference/Global_Objects/TypedArray)
- [`ArrayBuffer`](/en-US/docs/Web/JavaScript/Reference/Global_Objects/ArrayBuffer)