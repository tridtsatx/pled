---
name: java-no-raw-collection
languages: [java]
match: '(?-u:\b)new\s+(?:ArrayList|LinkedList|HashMap|LinkedHashMap|TreeMap|HashSet|LinkedHashSet|TreeSet|ArrayDeque|PriorityQueue|ConcurrentHashMap|CopyOnWriteArrayList)\s*\('
scope: code
severity: warn
max_per_turn: 2
---
Add the type arguments (`List<String> xs = new ArrayList<>();`) instead of the raw type, which turns off generic type checking.
