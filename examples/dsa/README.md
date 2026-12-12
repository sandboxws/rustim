# dsa

Data structures and algorithms, ported from a set of Python study notes
with their tests:

- a stack, a binary min-heap, a priority queue that threads can share, and
  union-find;
- an LRU cache with a time to live, and a cache that evicts by priority
  and then by recency;
- DFS and BFS on trees, graphs and grids, and 18 interview problems.

Each function is documented with its pattern, its steps, its complexity
and its pitfalls.

```
rim run --path examples/dsa     # the demo of every module
rim test --path examples/dsa    # 106 tests
```

The package is a library with a small binary. `src/lib.rim` lists the
modules in the order of study, and `src/main.rim` runs their demos. The
`test` blocks at the end of each module are the Python tests, and the
examples from the Python docstrings.

## Data structures

| Module | Contents |
|---|---|
| `stack` | `Stack[T]` over a `Vec` |
| `min_heap` | `MinHeap` in an array: `push`, `pop`, `down`, and `heapify` in O(n) |
| `priority_queue` | `PriorityQueue[T]`: lowest priority first, first in first out on ties, safe to share between threads |
| `dsu` | `Dsu`, disjoint-set union with union by size and path compression |
| `ordered_map` | `OrderedMap[K, V]`, the part of Python's `OrderedDict` that the LRU cache needs |
| `lru_cache` | `LruCache[K, V, C]`: least recently used eviction, an optional time to live, any clock |
| `priority_lru_cache` | `PriorityLruCache`: evicts the lowest priority, then the least recently used, from rings of nodes in an arena |

Where Rust is said to be hard for data structures, these show the usual
answers:

- **Nodes that point at each other.** In a doubly linked list or a ring,
  every node is pointed at by two others, so no node has the single owner
  that a `Box` stands for. `ordered_map` and `priority_lru_cache` keep
  their nodes in one `Vec`, and the links are indices into it.
  `Rc[RefCell[Node]]` with `Weak` back links would compile too, but every
  step along the list would then be a borrow checked at run time.
- **Sharing between threads.** `priority_queue` and `lru_cache` hold their
  state in a `Mutex`, so their methods take `self`, a shared reference.
  The queue's tests run 8 threads at once with `std.thread.scope`. The
  compiler checks the rest: a queue of values that cannot cross threads
  cannot be shared, and a cache whose clock is an `Rc` stays on one
  thread.

## Trees, graphs and grids

`trees` holds seven modules:

| Module | Contents |
|---|---|
| `helpers` | `TreeNode`, `build_tree` (LeetCode level order), `parse_tree` |
| `dfs` | preorder, inorder, postorder: recursive and with a stack |
| `bfs` | BFS order and the level loop |
| `practice_dfs` | 11 problems: max depth, invert, same tree, subtree, path sums, diameter, BST checks, k-th smallest, two kinds of lowest common ancestor |
| `practice_bfs` | 4 problems: right side view, min depth, zigzag, level averages |
| `graphs` | DFS and BFS with a visited set, shortest path, connected components |
| `practice_graphs` | 3 grid problems: flood fill, 01 matrix, shortest path in a binary matrix |

`trees` documents when to reach for DFS and when for BFS, and a practice
loop: delete a body, rebuild it, and run its tests.

## From Python to Rust

The algorithms and the order of their steps are the same, and the demos
print the same values. The following changed, because Rust asks for them.

### The data structures

| Python | Here | Why |
|---|---|---|
| `DSU`, `LRUCache`, `PriorityLRUCache` | `Dsu`, `LruCache`, `PriorityLruCache` | Rust names spell acronyms as words |
| `pop` or `peek` raises `IndexError`; `get` returns `-1` | they return `None` (`T?`, `i32?`) | the absence of a value is an `Option` |
| `node.prev`, `node.next` are objects; `node is other` | indices into an arena; `node == other` | a node with two owners cannot be a `Box` |
| `OrderedDict` | `OrderedMap`, written here | the standard library has none |
| `threading.Lock` around every method | a `Mutex` holding the state; methods take `self` | the lock is the only way in, so nothing can skip it |
| `peek` and `get` return the stored object | they return a clone | a reference could not outlive the lock |
| a priority is `int \| float` | `impl Into[f64]`, ordered with `total_cmp` | one type; `total_cmp` orders every `f64`, NaN included |
| `get` returns `None` for a miss and for a stored `None` | `None` for a miss, `Some(None)` for a stored `None` | the two are told apart |
| `timer=monotonic` as a keyword argument | `LruCache.new`, `with_ttl`, and `with_timer` with a clock of any closure type | there are no default arguments; the clock is a type parameter, so any closure will do |
| a negative capacity raises `ValueError` | a capacity is a `usize` | it cannot be negative, so its test went |
| an invalid ttl raises `ValueError` | `with_ttl` returns `Err("ttl must be finite and non-negative")` | an error is a value |
| `random.Random(seed)` in the tests | `rng.Rng`, a splitmix64, with the same seeds | no generator in the standard library; the models are the same, and the random steps differ |
| `object()` payloads compared with `is` | a `String` that is moved in and out, compared by `as_ptr` | the same allocation comes back, not a copy |

### The trees

| Python | Here | Why |
|---|---|---|
| `TreeNode \| None`, nodes shared by reference | `Box[TreeNode]?`, each node owned by its parent | the usual owned tree; functions that read take `&TreeNode?` |
| `node is p` | `std.ptr.eq(node, p)` | identity, where a problem compares nodes |
| `[3, 9, 20, None, None, 15, 7]` | `parse_tree("[3, 9, 20, null, null, 15, 7]")` | inputs paste as LeetCode prints them; `build_tree(&[i32?])` is the port of the Python function |
| a nested `def` appending to an outer list, `nonlocal best` | a nested `fn` that takes `&mut` | a closure cannot call itself |
| return `-1`, raise `ValueError` | return `None` (`usize?`, `i32?`) | the absence of a value is an `Option` |
| `-inf` and `inf` as BST bounds | `i64.MIN` and `i64.MAX` around `i32` values | no infinity for integers; widening keeps the range open |
| `low < val < high` | `low < val and val < high` | Rust has no chained comparison |
| `deque.popleft()` | `VecDeque.pop_front()` | the same queue |
| a dict of neighbour lists, a visited `set` | `Vec[Vec[usize]]` and `Vec[bool]`, indexed by node | the nodes are `0..n` |
| `0 <= nr < rows` | `checked_add_signed` and `< rows` | indices are `usize` and cannot be negative |
| `invert_tree` and `flood_fill` mutate and return their input | they take `&mut` and return nothing | the change in place is the result |
| CPython's limit of about 1000 frames | a fixed stack per thread | the iterative versions are tested on chains of a million nodes |

`TreeNode` has its own `Drop`, which frees the children with a loop:
dropping a chain of boxes otherwise recurses once per level. The
`practice/` drafts of the Python notes were not ported; they are rewrites
of the reference modules.
