---
name: java-prefer-java-time
languages: [java]
match: '(?-u:\b)new\s+(?:java\.util\.)?(?:Date|SimpleDateFormat|GregorianCalendar)\s*\(|(?-u:\b)Calendar\.getInstance\s*\('
scope: code
severity: warn
max_per_turn: 1
---
Use `java.time` (`Instant`, `LocalDate`, `ZonedDateTime`, `DateTimeFormatter`) instead of the legacy `Date`/`Calendar`/`SimpleDateFormat` APIs.
