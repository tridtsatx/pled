//! Word tables and [`Spec`]s of the C-family languages. Tables are
//! space-separated strings: compact, and a language can extend another's
//! (`C++` = C + extras, `Groovy` = Java + extras) by listing both.

use crate::syntax::clike::{BASE, Hash, Spec};

const JAVA_KW: &str = concat!(
    "abstract assert break case catch class const continue default do else enum extends final ",
    "finally for goto if implements import instanceof interface native new package private ",
    "protected public return static strictfp super switch synchronized this throw throws ",
    "transient try volatile while var record sealed permits yield true false null"
);
const JAVA_TY: &str = "boolean byte char short int long float double void";

pub(crate) const JAVA: Spec = Spec {
    keywords: &[JAVA_KW],
    types: &[JAVA_TY],
    annotations: true,
    triple: true,
    ..BASE
};

pub(crate) const GROOVY: Spec = Spec {
    keywords: &[JAVA_KW, "def trait in as"],
    types: &[JAVA_TY],
    annotations: true,
    triple: true,
    ..BASE
};

pub(crate) const KOTLIN: Spec = Spec {
    keywords: &[concat!(
        "as break class continue do else false for fun if in interface is null object package ",
        "return super this throw true try typealias typeof val var when while by catch ",
        "constructor finally get import init set where abstract actual annotation companion ",
        "const crossinline data enum expect external final infix inline inner internal ",
        "lateinit noinline open operator out override private protected public reified sealed ",
        "suspend tailrec vararg"
    )],
    types: &["Int Long Short Byte Float Double Boolean Char String Unit Any Nothing"],
    annotations: true,
    triple: true,
    ..BASE
};

const C_KW: &str = concat!(
    "auto break case const continue default do else enum extern for goto if inline register ",
    "restrict return sizeof static struct switch typedef union volatile while _Bool _Alignas ",
    "_Alignof _Atomic _Noreturn _Static_assert _Thread_local NULL true false"
);
const C_TY: &str = concat!(
    "void char short int long float double signed unsigned bool size_t ssize_t ptrdiff_t ",
    "intptr_t uintptr_t int8_t int16_t int32_t int64_t uint8_t uint16_t uint32_t uint64_t ",
    "wchar_t FILE"
);

pub(crate) const C: Spec = Spec {
    keywords: &[C_KW],
    types: &[C_TY],
    caps: false,
    hash: Hash::Preproc,
    ..BASE
};

pub(crate) const CPP: Spec = Spec {
    keywords: &[
        C_KW,
        concat!(
            "alignas alignof and and_eq asm bitand bitor catch class compl concept consteval ",
            "constexpr constinit const_cast co_await co_return co_yield decltype delete ",
            "dynamic_cast explicit export final friend mutable namespace new noexcept not ",
            "not_eq nullptr operator or or_eq override private protected public ",
            "reinterpret_cast requires static_assert static_cast template this thread_local ",
            "throw try typeid typename using virtual xor xor_eq"
        ),
    ],
    types: &[
        C_TY,
        concat!(
            "char8_t char16_t char32_t string wstring string_view vector map set unordered_map ",
            "unordered_set array pair tuple optional variant unique_ptr shared_ptr weak_ptr"
        ),
    ],
    cpp_raw: true,
    ..C
};

pub(crate) const CSHARP: Spec = Spec {
    keywords: &[concat!(
        "abstract as base break case catch checked class const continue default delegate do ",
        "else enum event explicit extern false finally fixed for foreach goto if implicit in ",
        "interface internal is lock namespace new null operator out override params private ",
        "protected public readonly ref return sealed sizeof stackalloc static struct switch ",
        "this throw true try typeof unchecked unsafe using virtual volatile while async await ",
        "var dynamic get set init value yield record partial where when with required global ",
        "nameof"
    )],
    types: &[
        "bool byte char decimal double float int long object sbyte short string uint ulong ushort void",
    ],
    hash: Hash::Preproc,
    triple: true,
    csharp_strings: true,
    ..BASE
};

pub(crate) const GO: Spec = Spec {
    keywords: &[concat!(
        "break case chan const continue default defer else fallthrough for func go goto if ",
        "import interface map package range return select struct switch type var nil true ",
        "false iota"
    )],
    types: &[concat!(
        "bool byte complex64 complex128 error float32 float64 int int8 int16 int32 int64 rune ",
        "string uint uint8 uint16 uint32 uint64 uintptr any comparable"
    )],
    backtick_raw: true,
    ..BASE
};

pub(crate) const SWIFT: Spec = Spec {
    keywords: &[concat!(
        "associatedtype class deinit enum extension fileprivate func import init inout ",
        "internal let open operator private precedencegroup protocol public rethrows static ",
        "struct subscript typealias var break case catch continue default defer do else ",
        "fallthrough for guard if in repeat return throw switch where while as await async ",
        "false is nil self super throws true try actor some any final lazy override mutating ",
        "nonmutating convenience required weak unowned indirect get set willSet didSet"
    )],
    types: &["Int Int8 Int16 Int32 Int64 UInt Double Float Bool String Character Void Any Self"],
    annotations: true,
    hash: Hash::Preproc,
    triple: true,
    ..BASE
};

pub(crate) const SCALA: Spec = Spec {
    keywords: &[concat!(
        "abstract case catch class def do else enum export extends false final finally for ",
        "forSome given if implicit import lazy match new null object override package private ",
        "protected return sealed super this throw trait true try type val var while with ",
        "yield using then end opaque inline transparent open"
    )],
    types: &[concat!(
        "Int Long Short Byte Float Double Boolean Char String Unit Any AnyRef AnyVal Nothing ",
        "Null List Map Set Seq Option Either Some None Future"
    )],
    annotations: true,
    triple: true,
    ..BASE
};

pub(crate) const DART: Spec = Spec {
    keywords: &[concat!(
        "abstract as assert async await base break case catch class const continue covariant ",
        "default deferred do dynamic else enum export extends extension external factory ",
        "false final finally for get hide if implements import in interface is late library ",
        "mixin new null on operator part required rethrow return sealed set show static super ",
        "switch sync this throw true try typedef var when while with yield"
    )],
    types: &["int double num bool void Never List Map Set Future Stream Iterable String Object"],
    annotations: true,
    triple: true,
    ..BASE
};

pub(crate) const PHP: Spec = Spec {
    keywords: &[concat!(
        "abstract and array as break callable case catch class clone const continue declare ",
        "default die do echo else elseif empty enddeclare endfor endforeach endif endswitch ",
        "endwhile enum eval exit extends final finally fn for foreach function global goto if ",
        "implements include include_once instanceof insteadof interface isset list match ",
        "namespace new or print private protected public readonly require require_once return ",
        "static switch throw trait try unset use var while xor yield true false null self ",
        "parent TRUE FALSE NULL"
    )],
    types: &["int float bool string object mixed void never iterable"],
    hash: Hash::Comment,
    triple: false,
    php: true,
    ..BASE
};
