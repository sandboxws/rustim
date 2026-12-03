# trees

DFS and BFS on trees, graphs and grids: reference implementations of the
traversals, and 18 interview problems, each documented with its pattern,
its steps, its complexity and its pitfalls. A port of a set of Python study
notes, with their tests.

```
rim run --path examples/trees     # the demo of every module
rim test --path examples/trees    # 34 tests
```

The package is a library with a small binary: `src/lib.rim` lists the
modules in the order of study, and `src/main.rim` runs their demos. The
`test` blocks at the end of each module are the Python tests and the
examples from the Python docstrings.

| Module | Contents |
|---|---|
| `helpers` | `TreeNode`, `build_tree` (LeetCode level order), `parse_tree` |
| `dfs` | preorder, inorder, postorder: recursive and with a stack |
| `bfs` | BFS order and the level loop |
| `practice_dfs` | 11 problems: max depth, invert, same tree, subtree, path sums, diameter, BST checks, k-th smallest, two kinds of lowest common ancestor |
| `practice_bfs` | 4 problems: right side view, min depth, zigzag, level averages |
| `graphs` | DFS and BFS with a visited set, shortest path, connected components |
| `practice_graphs` | 3 grid problems: flood fill, 01 matrix, shortest path in a binary matrix |

## From Python to Rust

The algorithms and the order of their steps are the same, and the demos
print the same values. These changed, because Rust asks for them:

| Python | Here | Why |
|---|---|---|
| `TreeNode \| None`, nodes shared by reference | `Box[TreeNode]?`, each node owned by its parent | the usual owned tree; functions that read take `&TreeNode?` |
| `node is p` | `std.ptr.eq(node, p)` | identity, where a problem compares nodes |
| `[3, 9, 20, None, None, 15, 7]` | `parse_tree("[3, 9, 20, null, null, 15, 7]")` | inputs paste as LeetCode prints them; `build_tree(&[i32?])` is the port of the Python function |
| a nested `def` appending to an outer list, `nonlocal best` | a nested `fn` that takes `&mut` | a closure cannot call itself |
| return `-1`, raise `ValueError` | return `None` (`usize?`, `i32?`) | no value is an `Option` |
| `-inf` and `inf` as BST bounds | `i64.MIN` and `i64.MAX` around `i32` values | no infinity for integers; widening keeps the range open |
| `low < val < high` | `low < val and val < high` | Rust has no chained comparison |
| `deque.popleft()` | `VecDeque.pop_front()` | the same queue |
| a dict of neighbour lists, a visited `set` | `Vec[Vec[usize]]` and `Vec[bool]`, indexed by node | the nodes are `0..n` |
| `0 <= nr < rows` | `checked_add_signed` and `< rows` | indices are `usize` and cannot be negative |
| `invert_tree` and `flood_fill` mutate and return their input | they take `&mut` and return nothing | the change in place is the result |
| CPython's limit of about 1000 frames | a fixed stack per thread | the iterative versions are tested on chains of a million nodes |

`TreeNode` has its own `Drop`, which frees the children with a loop:
dropping a chain of boxes otherwise recurses once per level. The `practice/`
drafts of the Python notes were not ported; they are rewrites of the
reference modules.
