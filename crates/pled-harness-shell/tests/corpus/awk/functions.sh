# awk: user-defined functions and recursion.
awk 'function f(n) { return n <= 1 ? 1 : n * f(n-1) } BEGIN{print f(5)}'
awk 'function add(a,b) {return a+b} BEGIN{print add(2,3)}'
