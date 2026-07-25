# Python (Programming Language) - Wikipedia

**Python** is a high-level, general-purpose programming language that prioritizes code readability and simplicity through significant indentation, an extensive standard library, and garbage collection.

## Key Characteristics

Python supports multiple programming paradigms with emphasis on object-oriented and dynamic typing. The language features:

- Whitespace-based indentation for block delimiters
- Duck typing with strong type enforcement
- Garbage collection and reference counting for memory management
- Optional type annotations (non-enforced)

## History

Guido van Rossum conceived Python in the late 1980s at Centrum Wiskunde & Informatica in the Netherlands as a successor to the ABC programming language. Implementation began in December 1989, with the first release (Python 0.9.0) in 1991.

The name derives from the British comedy series *Monty Python's Flying Circus*. Van Rossum served as lead developer until July 2018, when he announced his departure as "benevolent dictator for life." A five-member Steering Council now leads the project.

Major version milestones include:

- **Python 2.0** (October 2000): Added list comprehensions, cycle-detecting garbage collection, and Unicode support
- **Python 3.0** (December 2008): Major revision with breaking changes; Python 2.7 reached end-of-life in 2020
- **Current support** (as of 2026): Python 3.10, 3.11, 3.12, 3.13, and 3.14 receive security updates

## Design Philosophy

Python's core principles are summarized in the Zen of Python (PEP 20), emphasizing readability and simplicity. Notable maxims include: "Explicit is better than implicit" and "There should be one—and preferably only one—obvious way to do it."

The language prioritizes developer experience and readability over raw performance.

## Syntax Features

### Indentation
Python uses whitespace indentation rather than curly brackets, with four spaces as the recommended indent size.

### Statements
Python supports conventional control flow: `if`/`elif`/`else`, `for`, `while`, `try`/`except`/`finally`, `with`, `class`, `def`, `return`, `yield`, `import`, and pattern matching via `match`/`case` (Python 3.10+).

### Data Types
Built-in types include:
- Immutable: `bool`, `int`, `float`, `complex`, `str`, `bytes`, `tuple`, `frozenset`, `range`
- Mutable: `list`, `dict`, `set`, `bytearray`

### Operators
- Arithmetic: `+`, `-`, `*`, `/` (true division), `//` (floor division), `%`, `**`
- Comparison: `==`, `is`, `<`, `<=`, `>`, `>=`
- Logical: `and`, `or`, `not`
- Assignment: `=`, `:=` (walrus operator, Python 3.8+)
- Matrix multiplication: `@`

### Advanced Features
- List/generator/dictionary comprehensions
- Lambda expressions
- Tuple unpacking
- String formatting (%, `.format()`, f-strings)
- Array slicing with optional step parameter

## Libraries and Ecosystem

Python's "batteries-included" standard library includes modules for:
- Internet protocols (MIME, HTTP)
- GUI creation
- Database connectivity
- Pseudorandom number generation
- Regular expressions
- Unit testing

The Python Package Index (PyPI) contains over 614,000 third-party packages as of March 2025. Notable libraries include NumPy, Pandas, TensorFlow, Keras, Matplotlib, and scikit-learn for scientific computing and data analysis.

## Implementations

**CPython** is the reference implementation, written in C (C11 standard since 3.11). It compiles Python to bytecode executed on a virtual machine and runs on Windows, Unix-like systems, and macOS (including Apple M1 since 3.9.1).

Other implementations include:
- PyPy: JIT-compiled, supports Python 2.7.18+ and 3.11+
- Jython: Runs on Java Virtual Machine
- IronPython: Integrates with .NET framework
- MicroPython: Optimized for embedded systems
- Stackless Python: Thread-based concurrency

## Development Environments

### Command-line Tools
Most Python implementations include a REPL for interactive use. CPython bundles IDLE, a beginner-oriented IDE.

### Advanced IDEs
- PyCharm (JetBrains)
- Spyder
- Visual Studio Code with Python extension

### Browser-based Platforms
- Jupyter Notebooks (interactive computing)
- PythonAnywhere (hosting and IDE)
- Google Colab

## Typing System

Python uses duck typing—operations fail at runtime if objects lack required methods. Despite dynamic typing, Python enforces strong type semantics: operations like adding numbers and strings raise exceptions rather than attempting coercion.

Optional type annotations (PEP 484+) enable static analysis via external tools like **mypy** without runtime enforcement.

## Notable Design Decisions

- No `do...while` loops (considered harmful by Rossum)
- No tail call optimization or first-class continuations
- Generators provide coroutine-like functionality (sendable since 2.5)
- Distinction between expressions and statements enforced

## Influenced Languages

Python has influenced Apache Groovy, Boo, CoffeeScript, D, F#, Go, JavaScript, Julia, Mojo, Nim, Ruby, and Swift.

## Teaching and Adoption

Python is widely taught as an introductory programming language in educational settings and is extensively used in scientific computing, data analysis, web development, and artificial intelligence applications.