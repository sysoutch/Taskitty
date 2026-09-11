# Rust Clean Code Style Guide

This document defines the coding standards for Rust projects.

The goals are:

- Readable and maintainable code.
- Idiomatic Rust.
- Strong compile-time guarantees.
- Explicit ownership and error handling.
- Small, focused functions and modules.
- Predictable APIs.
- Minimal unnecessary complexity.
- Consistent formatting and linting.
- Safe defaults.
- Easy code review.

The project follows the standard Rust formatting conventions provided by
`rustfmt` and uses Clippy to detect non-idiomatic, suspicious, inefficient,
or unnecessarily complex code.

---

## 1. Core Principles

Follow these principles in order:

1. Correctness
2. Safety
3. Readability
4. Simplicity
5. Maintainability
6. Performance

Do not sacrifice correctness or readability for speculative performance.

Prefer boring, obvious code over clever code.

Good:

```rust
fn calculate_total(items: &[Item]) -> Money {
    items.iter().map(Item::price).sum()
}
````

 Avoid unnecessarily clever implementations that require the reader to\
 understand obscure iterator tricks, unsafe code, or complicated abstractions.

---

 ## 2\. Formatting

 Always format Rust code with `rustfmt`.

 Run:

```
cargo fmt
```

 CI should verify formatting:

```
cargo fmt --all -- --check
```

 ### Rules

 - Use 4 spaces for indentation.
- Never use tabs for indentation.
- Keep lines within approximately 100 characters.
- Do not leave trailing whitespace.
- Use the standard `rustfmt` formatting rather than manually formatting code.
- Do not fight `rustfmt`.
- Keep formatting changes separate from functional changes when practical.

 Example:

```
fn create_user(
    repository: &UserRepository,
    email: &str,
    name: &str,
) -> Result<User, UserError> {
    repository.create(email, name)
}
```

 Do not manually optimize formatting for personal preference.

---

 ## 3\. Naming

 Use Rust's conventional naming scheme.

 ### Types

 Use `UpperCamelCase`:

```
struct UserAccount;
enum PaymentStatus;
trait Repository;
```

 ### Functions and methods

 Use `snake_case`:

```
fn create_user() {}
fn calculate_total() {}
fn find_by_id() {}
```

 ### Variables

 Use `snake_case`:

```
let user_count = 10;
let connection_pool = create_pool();
```

 ### Constants and statics

 Use `SCREAMING_SNAKE_CASE`:

```
const MAX_RETRIES: u32 = 3;
static DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
```

 ### Modules

 Use `snake_case`:

```
mod user_repository;
mod payment_service;
```

 Avoid abbreviations unless they are universally understood.

 Prefer:

```
connection
configuration
request
response
```

 over:

```
conn
cfg
req
resp
```

 Short names are acceptable when the scope is very small and the meaning is\
 obvious.

 For example:

```
for i in 0..items.len() {
    // ...
}
```

 is acceptable when `i` is simply an index.

---

 ## 4\. Imports

 Keep imports at the beginning of the module.

 Prefer importing specific items:

```
use std::collections::HashMap;
use std::time::Duration;

use crate::user::User;
```

 Avoid unnecessarily broad imports:

```
use crate::*;
```

 Avoid deeply qualified names when a normal import improves readability:

```
use std::collections::HashMap;

let users = HashMap::new();
```

 instead of repeatedly writing:

```
let users = std::collections::HashMap::new();
```

 Keep imports organized by `rustfmt`.

---

 ## 5\. Module Structure

 Prefer small, cohesive modules.

 A module should have one clear responsibility.

 Good:

```
src/
├── main.rs
├── config.rs
├── error.rs
├── user/
│   ├── mod.rs
│   ├── model.rs
│   ├── repository.rs
│   └── service.rs
└── database/
    ├── mod.rs
    └── connection.rs
```

 Avoid putting unrelated functionality into a large module.

 A module containing thousands of lines should usually be investigated for\
 possible decomposition.

 Do not create modules purely to satisfy an arbitrary line-count rule.\
 Split modules according to responsibility and cohesion.

---

 ## 6\. Functions

 Functions should do one thing well.

 Prefer:

```
fn validate_email(email: &str) -> Result<(), ValidationError> {
    // ...
}
```

 over a function that validates input, accesses the database, sends an email,\
 logs information, and modifies application state.

 ### Function size

 There is no absolute maximum function size.

 However, a function should be considered for refactoring when:

 - It has many unrelated responsibilities.
- It contains deeply nested control flow.
- It requires extensive comments explaining what each section does.
- It has many parameters.
- It is difficult to test independently.
- The reader cannot understand its purpose quickly.

 Prefer extracting meaningful operations:

```
fn create_order(request: CreateOrderRequest) -> Result<Order, OrderError> {
    validate_request(&request)?;
    let order = build_order(request)?;
    persist_order(&order)?;
    Ok(order)
}
```

 Avoid extracting trivial one-line functions when doing so makes the code\
 harder to follow.

---

 ## 7\. Function Arguments

 Prefer a small number of meaningful parameters.

 Avoid:

```
fn create_user(
    name: String,
    email: String,
    age: u32,
    active: bool,
    admin: bool,
    verified: bool,
) -> User {
    // ...
}
```

 When several parameters form a meaningful concept, introduce a struct:

```
struct CreateUserRequest {
    name: String,
    email: String,
    age: u32,
    active: bool,
    admin: bool,
    verified: bool,
}

fn create_user(request: CreateUserRequest) -> User {
    // ...
}
```

 Avoid excessive boolean parameters:

```
create_user(true, false, true);
```

 Prefer explicit types:

```
create_user(CreateUserOptions {
    active: true,
    admin: false,
    verified: true,
});
```

---

 ## 8\. Ownership and Borrowing

 Prefer borrowing when ownership is not required.

 Prefer:

```
fn print_name(name: &str) {
    println!("{name}");
}
```

 over:

```
fn print_name(name: String) {
    println!("{name}");
}
```

 when the function does not need to own the string.

 Use `&str` for read-only string input unless ownership is required.

 Prefer:

```
fn find_user(users: &[User], id: UserId) -> Option<&User> {
    users.iter().find(|user| user.id == id)
}
```

 over unnecessarily cloning data.

 Do not introduce unnecessary:

```
.clone()
```

 to silence ownership errors.

 Instead, understand whether the function should:

 - Borrow.
- Mutably borrow.
- Take ownership.
- Return ownership.
- Move the value.
- Clone intentionally.

 A clone should generally have a clear reason.

 Good:

```
let cached_user = user.clone();
cache.insert(user.id, cached_user);
```

 The clone is intentional because two owners are required.

 Avoid:

```
some_function(value.clone());
```

 when the clone only exists because the ownership model has not been designed\
 properly.

---

 ## 9\. Prefer Types Over Comments

 Use the type system to express invariants whenever practical.

 Avoid:

```
// This string must always contain a valid email address.
struct User {
    email: String,
}
```

 Prefer:

```
struct Email(String);
```

 with validation at construction:

```
impl Email {
    fn parse(value: &str) -> Result<Self, EmailError> {
        // Validate.
        Ok(Self(value.to_owned()))
    }
}
```

 Types should make invalid states difficult to represent.

---

 ## 10\. Option

 Use `Option<T>` when a value may legitimately be absent.

 Prefer:

```
fn find_user(id: UserId) -> Option<User> {
    // ...
}
```

 over:

```
fn find_user(id: UserId) -> User {
    // Return a special "empty" user.
}
```

 Avoid using sentinel values such as:

```
0
""
-1
```

 to represent missing values when `Option<T>` expresses the intent better.

 Prefer:

```
Option<UserId>
```

 over:

```
UserId(0)
```

 when zero does not represent a valid ID.

---

 ## 11\. Result and Error Handling

 Use `Result<T, E>` for operations that can fail.

 Do not silently ignore errors.

 Avoid:

```
let _ = save_user(user);
```

 unless ignoring the error is explicitly intentional.

 Prefer:

```
save_user(user)?;
```

 or:

```
if let Err(error) = save_user(user) {
    log_error(error);
}
```

 when recovery is intentional.

 ### Propagate errors

 Prefer:

```
fn load_user(id: UserId) -> Result<User, UserError> {
    let row = database.find_user(id)?;
    let user = User::try_from(row)?;
    Ok(user)
}
```

 over deeply nested:

```
match database.find_user(id) {
    Ok(row) => match User::try_from(row) {
        Ok(user) => Ok(user),
        Err(error) => Err(error),
    },
    Err(error) => Err(error),
}
```

 ### Error messages

 Errors should explain:

 - What failed.
- Which operation failed.
- Relevant context.
- The underlying cause when appropriate.

 Prefer:

```
return Err(Error::Database {
    operation: "load user",
    source: error,
});
```

 over:

```
return Err(Error::Database);
```

 when the additional context is useful.

---

 ## 12\. `unwrap()` and `expect()`

 Avoid `unwrap()` in production code unless failure is genuinely impossible and\
 the invariant is obvious.

 Avoid:

```
let user = users.get(&id).unwrap();
```

 Prefer:

```
let user = users.get(&id).ok_or(UserError::NotFound)?;
```

 If an invariant truly makes failure impossible, prefer `expect()` with a useful\
 message:

```
let config = CONFIG
    .get()
    .expect("CONFIG must be initialized before starting the server");
```

 The message should explain the invariant.

 Do not use:

```
.expect("oops")
```

---

 ## 13\. `panic!`

 Do not use `panic!` for normal application errors.

 Bad:

```
fn load_user(id: UserId) -> User {
    match repository.find(id) {
        Some(user) => user,
        None => panic!("user not found"),
    }
}
```

 Prefer:

```
fn load_user(id: UserId) -> Result<User, UserError> {
    repository
        .find(id)
        .ok_or(UserError::NotFound)
}
```

 Panics may be appropriate for violated programmer invariants or unrecoverable\
 conditions.

 Document such invariants clearly.

---

 ## 14\. Pattern Matching

 Prefer exhaustive pattern matching when it improves correctness and\
 readability.

 Good:

```
match status {
    Status::Pending => handle_pending(),
    Status::Completed => handle_completed(),
    Status::Failed => handle_failed(),
}
```

 Avoid using `_` when explicitly handling every meaningful variant provides\
 better protection against future changes.

 Prefer:

```
match status {
    Status::Pending => handle_pending(),
    Status::Completed => handle_completed(),
    Status::Failed => handle_failed(),
}
```

 over:

```
match status {
    Status::Pending => handle_pending(),
    _ => handle_other(),
}
```

 when new variants should require explicit handling.

 Use `if let` when only one pattern is relevant:

```
if let Some(user) = user {
    process_user(user);
}
```

 Use `let else` when early-returning from an invalid or missing case makes the\
 main path easier to read:

```
let Some(user) = find_user(id) else {
    return Err(UserError::NotFound);
};

process_user(user);
```

---

 ## 15\. Control Flow

 Prefer early returns for invalid conditions.

 Good:

```
fn process(user: &User) -> Result<(), Error> {
    if !user.is_active() {
        return Err(Error::InactiveUser);
    }

    if !user.is_verified() {
        return Err(Error::UnverifiedUser);
    }

    process_active_user(user)
}
```

 Avoid unnecessary nesting:

```
fn process(user: &User) -> Result<(), Error> {
    if user.is_active() {
        if user.is_verified() {
            process_active_user(user)
        } else {
            Err(Error::UnverifiedUser)
        }
    } else {
        Err(Error::InactiveUser)
    }
}
```

 Keep the happy path visually obvious.

---

 ## 16\. Iterators

 Prefer iterators when they make the code clearer.

 Good:

```
let active_users = users
    .iter()
    .filter(|user| user.is_active())
    .collect::<Vec<_>>();
```

 Avoid manually managing indexes when iteration expresses the intent:

```
for index in 0..users.len() {
    let user = &users[index];
    // ...
}
```

 Prefer:

```
for user in &users {
    // ...
}
```

 Do not use iterators merely to make code shorter.

 This is not automatically better:

```
users.iter().filter(...).map(...).collect(...)
```

 If a simple loop is substantially easier to understand, use the loop.

---

 ## 17\. `match` vs Boolean Logic

 Prefer explicit logic when it communicates intent.

 Avoid:

```
if condition_a && !condition_b || condition_c {
    // ...
}
```

 when parentheses or named predicates would make the logic easier to understand.

 Prefer:

```
let can_process = condition_a && !condition_b;
let should_process = can_process || condition_c;

if should_process {
    // ...
}
```

 For complicated business rules, create named functions:

```
if user.can_submit_order() {
    submit_order(user)?;
}
```

---

 ## 18\. Struct Design

 Prefer structs that represent meaningful domain concepts.

 Good:

```
struct User {
    id: UserId,
    email: Email,
    created_at: DateTime,
}
```

 Avoid large "everything" structs containing unrelated state.

 Prefer private fields when invariants need to be maintained:

```
pub struct Email {
    value: String,
}

impl Email {
    pub fn parse(value: &str) -> Result<Self, EmailError> {
        // Validate.
        Ok(Self {
            value: value.to_owned(),
        })
    }

    pub fn as_str(&self) -> &str {
        &self.value
    }
}
```

 Do not make fields public merely for convenience.

---

 ## 19\. Enums

 Use enums to represent mutually exclusive states.

 Prefer:

```
enum PaymentStatus {
    Pending,
    Completed,
    Failed,
}
```

 over:

```
struct PaymentStatus {
    pending: bool,
    completed: bool,
    failed: bool,
}
```

 Enums prevent invalid combinations.

 Add associated data when it belongs to a particular state:

```
enum PaymentStatus {
    Pending,
    Completed {
        transaction_id: TransactionId,
    },
    Failed {
        reason: String,
    },
}
```

---

 ## 20\. Traits

 Use traits to express behavior or abstraction boundaries.

 Do not create a trait merely because a type has several methods.

 Avoid unnecessary abstraction:

```
trait UserServiceTrait {
    fn create_user(&self);
}

struct UserService;

impl UserServiceTrait for UserService {
    // ...
}
```

 if the trait has only one implementation and there is no meaningful abstraction\
 boundary.

 Traits are particularly useful for:

 - Dependency inversion.
- Generic behavior.
- Test seams.
- Pluggable implementations.
- Shared domain behavior.

 Prefer narrow traits over large "god traits".

---

 ## 21\. Generics

 Use generics when they provide meaningful reuse or type safety.

 Avoid unnecessary generic complexity.

 Bad:

```
fn process<T, U, V, W>(value: T) -> U
where
    T: SomeTrait<V>,
    U: AnotherTrait<W>,
    V: Clone,
    W: Default,
{
    // ...
}
```

 when the generic abstraction does not provide real value.

 Prefer simple concrete types when the code has only one meaningful implementation.

---

 ## 22\. Lifetimes

 Do not add explicit lifetime annotations unless they are necessary or improve\
 clarity.

 Prefer:

```
fn first(items: &[Item]) -> Option<&Item> {
    items.first()
}
```

 over unnecessarily verbose lifetime annotations:

```
fn first<'a>(items: &'a [Item]) -> Option<&'a Item> {
    items.first()
}
```

 Use explicit lifetimes when the relationship between borrowed values is part\
 of the API or required by the compiler.

---

 ## 23\. Cloning

 Treat `.clone()` as an intentional operation.

 Before cloning, ask:

 1. Can I borrow instead?
2. Can ownership be transferred?
3. Can the function signature be changed?
4. Is the value cheap to copy?
5. Is the clone actually required?

 Avoid clone-driven programming:

```
let value = expensive_object.clone();
process(value.clone());
save(value.clone());
```

 Prefer designing ownership correctly.

 If a clone is necessary, keep it explicit.

---

 ## 24\. Copy

 Use `Copy` only for small, simple value types where implicit copying is\
 natural.

 Good examples often include:

```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct UserId(u64);
```

 Do not implement `Copy` simply because cloning happens to be cheap.

---

 ## 25\. Collections

 Choose the collection based on semantics.

 Use:

 - `Vec<T>` for ordered sequences.
- `HashMap<K, V>` for hash-based key/value lookup.
- `BTreeMap<K, V>` when ordered keys are useful.
- `HashSet<T>` for hash-based membership.
- `BTreeSet<T>` when ordered membership is useful.
- `VecDeque<T>` for queue/deque behavior.

 Do not default to `Vec` for every data structure.

 Document non-obvious performance requirements.

---

 ## 26\. Strings

 Use `&str` for borrowed string input.

 Use `String` when ownership is required.

 Prefer:

```
fn greet(name: &str) -> String {
    format!("Hello, {name}")
}
```

 over:

```
fn greet(name: String) -> String {
    format!("Hello, {name}")
}
```

 when the function does not need to own `name`.

 Avoid unnecessary conversions:

```
value.to_string().as_str()
```

 especially when the temporary value immediately becomes invalid.

---

 ## 27\. `String` vs `&str` in Structs

 Use `String` when the struct owns the string:

```
struct User {
    name: String,
}
```

 Use `&str` only when the struct is intentionally borrowing from another\
 owner:

```
struct UserView<'a> {
    name: &'a str,
}
```

 Do not introduce lifetime parameters unnecessarily.

---

 ## 28\. Numeric Types

 Choose numeric types based on domain semantics.

 Do not blindly use `i32` or `usize` everywhere.

 Examples:

```
struct UserId(u64);
struct MoneyCents(i64);
struct RetryCount(u32);
```

 Newtypes can prevent accidental mixing of values with different meanings.

 Avoid using floating-point values for exact monetary calculations.

---

 ## 29\. Newtypes

 Use newtypes when two values have the same underlying representation but\
 different meanings.

 Good:

```
struct UserId(u64);
struct OrderId(u64);
```

 This prevents accidentally passing an `OrderId` where a `UserId` is expected.

 Avoid creating newtypes for every primitive unless the semantic distinction\
 provides real value.

---

 ## 30\. Constants

 Use named constants for meaningful values.

 Bad:

```
if retries > 3 {
    // ...
}
```

 Prefer:

```
const MAX_RETRIES: u32 = 3;

if retries > MAX_RETRIES {
    // ...
}
```

 Do not replace every number with a constant. Literal values that are obvious\
 and local may remain literals.

---

 ## 31\. Comments

 Comments should explain **why**, not restate **what** the code already says.

 Bad:

```
// Increment count by one.
count += 1;
```

 Good:

```
// The external API limits requests to 100 per minute.
rate_limiter.increment();
```

 Prefer code that explains itself:

```
let active_users = users.iter().filter(|user| user.is_active());
```

 over:

```
// Filter the users to find active users.
let active_users = users.iter().filter(|user| user.is_active());
```

 Use comments for:

 - Non-obvious design decisions.
- Workarounds.
- External constraints.
- Safety invariants.
- Performance considerations.
- Reasons a seemingly simpler solution is incorrect.

---

 ## 32\. Documentation

 Public APIs should have useful documentation.

 Prefer:

```
/// Parses an email address and validates its syntax.
///
/// Returns `EmailError` if the value is invalid.
pub fn parse(value: &str) -> Result<Self, EmailError> {
    // ...
}
```

 Documentation should focus on:

 - What the API does.
- Important invariants.
- Errors.
- Panics.
- Safety requirements.
- Side effects.
- Performance characteristics when relevant.

 Do not write documentation that merely repeats the function name.

 Bad:

```
/// Gets the user.
pub fn get_user() -> User {
    // ...
}
```

---

 ## 33\. `unsafe`

 Avoid `unsafe` unless it provides a clear and necessary benefit.

 Every `unsafe` block must have a clear safety justification.

 Prefer isolating unsafe code behind a small safe abstraction.

 Good structure:

```
// SAFETY:
// - `ptr` is valid for reads.
// - The memory remains allocated for the duration of this operation.
// - The pointer is properly aligned.
unsafe {
    read_from_ptr(ptr)
}
```

 Do not spread unsafe operations throughout otherwise safe application code.

 If unsafe code is necessary, keep the unsafe boundary as small as possible.

---

 ## 34\. Concurrency

 Prefer Rust's ownership system to enforce safe concurrency.

 Avoid shared mutable state unless it is necessary.

 Prefer message passing or ownership transfer where appropriate.

 When using synchronization primitives, choose the simplest suitable primitive:

 - `Mutex<T>`
- `RwLock<T>`
- `Arc<T>`
- channels
- atomics

 Do not use `Arc<Mutex<T>>` automatically.

 Ask whether ownership can be redesigned to avoid shared mutable state.

---

 ## 35\. Async Code

 Do not block inside async functions.

 Avoid blocking operations such as synchronous filesystem or network calls\
 inside an async runtime unless explicitly intended and isolated.

 Prefer async-compatible APIs.

 Keep async boundaries clear.

 Do not make every function async simply because a higher-level function is\
 async.

 Use async only where asynchronous behavior is actually required.

---

 ## 36\. Database Code

 Keep database access separate from business logic when practical.

 Prefer:

```
HTTP/API layer
    ↓
Application/service layer
    ↓
Repository/data-access layer
    ↓
Database
```

 Avoid putting SQL/database calls throughout unrelated domain code.

 Use transactions explicitly when multiple operations must succeed or fail\
 together.

 Do not silently ignore database errors.

 Avoid constructing SQL by string concatenation when parameterized queries are\
 available.

---

 ## 37\. Serialization

 Keep serialization models separate from domain models when their purposes\
 differ.

 For example:

```
struct CreateUserRequest {
    name: String,
    email: String,
}

struct User {
    id: UserId,
    name: String,
    email: Email,
}
```

 Do not expose internal domain structures as API contracts merely for\
 convenience.

 Use explicit conversions:

```
impl From<User> for UserResponse {
    fn from(user: User) -> Self {
        Self {
            id: user.id,
            name: user.name,
        }
    }
}
```

---

 ## 38\. API Boundaries

 Validate input at boundaries.

 Examples:

 - HTTP requests.
- CLI arguments.
- Environment variables.
- Configuration files.
- Database records.
- External APIs.

 After validation, internal code should be able to rely on the resulting\
 invariants.

 Prefer:

```
external input
    ↓
parse
    ↓
validate
    ↓
typed domain value
    ↓
business logic
```

 rather than passing raw strings and unchecked values throughout the system.

---

 ## 39\. Avoid Boolean Soup

 Avoid APIs like:

```
create_user(true, false, true, false);
```

 Use named configuration:

```
create_user(CreateUserOptions {
    active: true,
    admin: false,
    verified: true,
    send_welcome_email: false,
});
```

 This makes call sites self-documenting.

---

 ## 40\. Avoid Deep Nesting

 Avoid deeply nested blocks.

 Bad:

```
if user.is_active() {
    if user.is_verified() {
        if account.has_credit() {
            if !account.is_locked() {
                process(account);
            }
        }
    }
}
```

 Prefer guard clauses:

```
if !user.is_active() {
    return;
}

if !user.is_verified() {
    return;
}

if !account.has_credit() {
    return;
}

if account.is_locked() {
    return;
}

process(account);
```

---

 ## 41\. Avoid Premature Abstraction

 Do not introduce a trait, generic, service, repository, factory, builder, or\
 framework abstraction simply because it might be useful later.

 Prefer:

```
fn create_user(repository: &UserRepository) -> Result<User, Error> {
    // ...
}
```

 over introducing five abstraction layers for a single implementation.

 Abstract when there is a real reason:

 - Multiple implementations.
- Testing boundary.
- External dependency.
- Domain concept.
- Repeated behavior with meaningful semantics.

---

 ## 42\. Avoid God Objects

 Avoid types that know everything and do everything.

 Bad:

```
struct Application {
    database: Database,
    email: EmailClient,
    cache: Cache,
    users: Vec<User>,
    orders: Vec<Order>,
    payments: Payments,
    // hundreds of fields...
}
```

 Split responsibilities into cohesive components.

---

 ## 43\. Avoid God Functions

 A function should not:

 - Parse HTTP input.
- Validate business rules.
- Query the database.
- Send emails.
- Format HTML.
- Log metrics.
- Handle retries.
- Perform unrelated transformations.

 Split these responsibilities into meaningful units.

---

 ## 44\. Builders

 Use builders when construction has:

 - Many optional fields.
- Multiple configuration stages.
- Complex validation.
- A meaningful fluent construction API.

 Do not create builders for simple structs.

 Prefer:

```
let user = User {
    id,
    name,
};
```

 over a builder containing only two required fields.

---

 ## 45\. Derives

 Use appropriate derives when they accurately represent the type.

 Common examples:

```
#[derive(Debug, Clone, PartialEq, Eq)]
struct User {
    // ...
}
```

 For enums and value objects, consider:

```
Debug
Clone
Copy
PartialEq
Eq
Hash
Ord
PartialOrd
```

 only when the semantics are correct.

 Do not derive `Copy` or `Hash` merely because the compiler allows it.

---

 ## 46\. Visibility

 Default to private.

 Expose only what other modules need.

 Prefer:

```
struct User {
    id: UserId,
}
```

 over:

```
pub struct User {
    pub id: UserId,
}
```

 unless public field access is part of the intended API.

 Keep implementation details private.

---

 ## 47\. Testing

 Every non-trivial behavior should have tests.

 Tests should focus on behavior rather than implementation details.

 Prefer:

```
#[test]
fn rejects_invalid_email() {
    let result = Email::parse("not-an-email");

    assert!(result.is_err());
}
```

 over tests that verify private implementation details.

 ### Test names

 Use descriptive test names:

```
#[test]
fn rejects_expired_token() {}

#[test]
fn returns_not_found_when_user_does_not_exist() {}
```

 Avoid:

```
#[test]
fn test1() {}

#[test]
fn works() {}
```

---

 ## 48\. Unit Tests

 Keep unit tests close to the code when appropriate:

```
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calculates_total() {
        // ...
    }
}
```

 Test important edge cases:

 - Empty input.
- Boundary values.
- Invalid input.
- Missing values.
- Duplicate values.
- Error conditions.
- Maximum/minimum values.
- Concurrency behavior where relevant.

---

 ## 49\. Integration Tests

 Use integration tests for public behavior and system boundaries.

 Typical structure:

```
tests/
├── authentication.rs
├── users.rs
└── payments.rs
```

 Integration tests should behave like a real consumer of the crate/application\
 where practical.

---

 ## 50\. Property-Based Testing

 Consider property-based testing when behavior has strong invariants.

 Examples:

 - Parsers.
- Serialization.
- Mathematical operations.
- Collections.
- State machines.
- Protocol implementations.

 Use it when it provides meaningful coverage, not because it is fashionable.

---

 ## 51\. Error Types

 Prefer meaningful domain errors.

 Example:

```
#[derive(Debug)]
enum UserError {
    NotFound,
    InvalidEmail,
    AlreadyExists,
    Database(DatabaseError),
}
```

 Avoid using strings as the primary error representation:

```
Result<User, String>
```

 for substantial applications.

 Use structured errors when callers need to distinguish failure cases.

---

 ## 52\. Error Context

 Preserve the underlying cause when wrapping errors.

 Prefer:

```
load_config()
    .map_err(|error| ConfigError::Load {
        source: error,
    })?;
```

 over:

```
load_config()
    .map_err(|_| ConfigError::Load)?;
```

 unless the underlying error is intentionally not exposed.

 Errors should retain enough context to diagnose failures.

---

 ## 53\. Logging

 Log at meaningful boundaries.

 Avoid logging the same error repeatedly at every layer.

 Bad:

```
repository: database error
service: repository error
handler: service error
server: handler error
```

 Prefer adding context as the error travels upward and logging at the\
 appropriate boundary.

 Never log secrets:

 - Passwords.
- API keys.
- Access tokens.
- Session tokens.
- Private keys.
- Sensitive personal data.

---

 ## 54\. Configuration

 Do not scatter configuration constants throughout the application.

 Prefer:

```
struct Config {
    database_url: String,
    server_port: u16,
    max_connections: u32,
}
```

 Load and validate configuration near application startup.

 Fail fast when required configuration is missing or invalid.

---

 ## 55\. Environment Variables

 Parse environment variables into typed configuration.

 Avoid:

```
let port = std::env::var("PORT").unwrap();
```

 Prefer:

```
let port = std::env::var("PORT")?
    .parse::<u16>()?;
```

 Validate ranges and semantic constraints after parsing.

---

 ## 56\. Dependencies

 Prefer well-maintained dependencies with:

 - Active maintenance.
- Clear licensing.
- Good documentation.
- A reasonable dependency tree.
- A strong community when appropriate.
- No unnecessary overlap with existing dependencies.

 Do not add a dependency for functionality that is trivial to implement and\
 does not justify the maintenance cost.

 Conversely, do not reinvent substantial, well-established functionality without\
 a good reason.

---

 ## 57\. Dependency Versions

 Keep dependencies updated intentionally.

 Review dependency updates for:

 - Breaking changes.
- Security fixes.
- MSRV changes.
- Behavioral changes.
- License changes.
- Transitive dependency changes.

 Use automated tooling where appropriate, but review important updates.

---

 ## 58\. Cargo.toml

 Keep package metadata accurate.

 Specify the Rust edition explicitly:

```
[package]
edition = "2024"
```

 If the project has an MSRV, specify it:

```
rust-version = "1.xx"
```

 Keep dependency declarations clean and intentional.

 Do not include unused dependencies.

---

 ## 59\. Formatting and Linting Configuration

 Use `rustfmt` as the formatting authority.

 A project may use:

```
# rustfmt.toml

style_edition = "2024"
```

 when the project intentionally adopts the Rust 2024 style edition.

 Do not maintain large collections of formatting overrides without a strong\
 reason.

 Prefer standard formatting.

---

 ## 60\. Clippy

 Run Clippy regularly:

```
cargo clippy --all-targets --all-features
```

 For CI, prefer:

```
cargo clippy --all-targets --all-features -- -D warnings
```

 Warnings should generally be fixed rather than ignored.

 Use `#[allow(...)]` only when the lint is intentionally inappropriate.

 When allowing a lint, prefer a narrow scope:

```
#[allow(clippy::some_lint)]
fn special_case() {
    // ...
}
```

 over disabling the lint globally.

 If an allow is non-obvious, explain why.

 Clippy's `correctness` lints should receive particular attention.\
 Complexity and performance lints should generally be evaluated rather than\
 blindly suppressed.

---

 ## 61\. Clippy Policy

 Recommended baseline:

```
#![warn(clippy::all)]
```

 Projects may additionally enable selected pedantic lints:

```
#![warn(clippy::pedantic)]
```

 Do not automatically enable every Clippy restriction.

 Choose stricter lints intentionally based on project needs.

 A practical policy is:

 - `correctness`: fix.
- `suspicious`: normally fix.
- `complexity`: normally simplify.
- `perf`: normally fix.
- `style`: normally follow.
- `pedantic`: selectively adopt.
- `restriction`: selectively adopt.
- `nursery`: adopt selectively and review carefully.

---

 ## 62\. CI

 Every pull request should run at minimum:

```
cargo fmt --all -- --check
cargo check --all-targets --all-features
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets --all-features
```

 For workspaces, use workspace-wide commands where appropriate:

```
cargo fmt --all -- --check
cargo check --workspace --all-targets --all-features
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-targets --all-features
```

---

 ## 63\. Warnings

 Do not leave compiler warnings unresolved.

 Avoid:

```
#[allow(dead_code)]
```

 simply to make CI pass.

 If something is genuinely intentionally unused, document why.

 Warnings often indicate:

 - Dead code.
- Incorrect assumptions.
- Missing error handling.
- Unused dependencies.
- API design problems.
- Refactoring leftovers.

---

 ## 64\. Unsafe and FFI Boundaries

 Keep FFI and unsafe code isolated.

 Prefer an architecture like:

```
safe application code
        |
        v
safe wrapper
        |
        v
unsafe / FFI implementation
```

 rather than allowing unsafe operations throughout the application.

 Document:

 - Preconditions.
- Pointer validity.
- Ownership.
- Aliasing.
- Thread safety.
- Lifetime assumptions.

---

 ## 65\. Macros

 Prefer normal Rust code over macros when normal Rust can express the behavior\
 clearly.

 Macros are appropriate when they provide meaningful compile-time generation\
 or syntax that cannot reasonably be expressed otherwise.

 Avoid macros that obscure control flow or make debugging difficult.

---

 ## 66\. `unsafe` Is Not an Optimization Shortcut

 Do not use unsafe merely because it might be faster.

 First consider:

 - Better data structures.
- Better algorithms.
- Fewer allocations.
- Better ownership.
- Iterator optimization.
- Compiler optimizations.
- Profiling results.

 Performance changes should generally be driven by measurements.

---

 ## 67\. Performance

 Do not optimize based solely on intuition.

 When performance matters:

 1. Measure.
2. Identify the bottleneck.
3. Change the implementation.
4. Measure again.
5. Keep the simpler implementation if the difference is insignificant.

 Prefer:

```
let values = Vec::with_capacity(expected_size);
```

 when there is a demonstrated reason to reduce reallocations.

 Do not add capacity calculations everywhere without evidence.

---

 ## 68\. Allocations

 Be aware of unnecessary allocations.

 Avoid:

```
format!("{}", value)
```

 when no allocation is needed.

 Prefer:

```
format!("value={value}")
```

 when formatting is actually required.

 For APIs that only inspect strings, prefer borrowing:

```
fn process(value: &str)
```

 rather than forcing callers to allocate.

 Do not eliminate allocations at the expense of significantly worse readability\
 unless profiling justifies it.

---

 ## 69\. Returning Collections

 Return owned collections when ownership is appropriate:

```
fn load_users() -> Vec<User> {
    // ...
}
```

 Return slices when the caller should borrow existing data:

```
fn users(&self) -> &[User] {
    &self.users
}
```

 Do not return unnecessary clones:

```
fn users(&self) -> Vec<User> {
    self.users.clone()
}
```

 if a borrowed view is sufficient.

---

 ## 70\. API Design

 Public APIs should:

 - Have clear names.
- Have predictable ownership.
- Return meaningful errors.
- Avoid unnecessary generics.
- Avoid unnecessary lifetime complexity.
- Avoid surprising side effects.
- Document important invariants.

 Prefer APIs that make incorrect usage difficult.

---

 ## 71\. Side Effects

 Keep side effects visible.

 Functions that perform I/O, mutate global state, access databases, or make\
 network calls should be distinguishable from pure transformations.

 Prefer:

```
fn calculate_total(items: &[Item]) -> Money
```

 for pure computation.

 And:

```
async fn save_order(repository: &Repository, order: &Order) -> Result<(), Error>
```

 for I/O.

 Do not hide expensive or externally visible behavior inside innocently named\
 functions.

---

 ## 72\. Time

 Do not use system time directly throughout business logic when deterministic\
 testing matters.

 Prefer injecting a clock abstraction or passing the current time into logic.

 Instead of:

```
if expires_at < SystemTime::now() {
    // ...
}
```

 consider an API where the current time is supplied at the boundary.

 This makes tests deterministic.

---

 ## 73\. Randomness

 Do not create random values inside business logic when deterministic testing\
 is required.

 Prefer injecting a random source or generating random values at an\
 appropriate boundary.

---

 ## 74\. Global State

 Avoid mutable global state.

 Prefer explicitly passing dependencies:

```
fn process(user: &User, repository: &Repository) -> Result<(), Error> {
    // ...
}
```

 over hidden global dependencies.

 Global immutable configuration may be acceptable when initialization and\
 lifetime semantics are clear.

---

 ## 75\. Dependency Injection

 Prefer explicit dependency injection through function or struct parameters.

 Good:

```
struct UserService<R> {
    repository: R,
}
```

 when generic abstraction is actually useful.

 Or:

```
struct UserService {
    repository: UserRepository,
}
```

 when a concrete dependency is sufficient.

 Avoid dependency injection frameworks unless the project genuinely benefits\
 from one.

---

 ## 76\. Domain Logic

 Business rules should live in the domain/application layer rather than being\
 duplicated across:

 - HTTP handlers.
- Database repositories.
- CLI commands.
- Background jobs.

 Bad:

```
HTTP handler -> validation rules
CLI command  -> different validation rules
worker       -> third validation rules
```

 Prefer:

```
HTTP handler ─┐
CLI command  ─┼──> domain/application logic
worker       ─┘
```

---

 ## 77\. Conversion Traits

 Use standard conversion traits when they represent natural conversions.

 Examples:

```
From
Into
TryFrom
TryInto
AsRef
AsMut
```

 Prefer:

```
let user: User = row.try_into()?;
```

 when the conversion naturally fits `TryFrom`.

 Avoid creating methods such as:

```
convert_to_user()
```

 when a standard conversion trait accurately describes the operation.

---

 ## 78\. Default Implementations

 Implement `Default` when there is a meaningful, unsurprising default.

 Do not implement `Default` merely because a type can technically have one.

 A default should produce a valid and sensible value.

---

 ## 79\. Equality

 Implement equality according to domain semantics.

 Ask:

 - Should every field participate in equality?
- Is identity based on an ID?
- Is this a value object?
- Does equality have surprising behavior?

 Do not derive `PartialEq` and `Eq` automatically for every type without\
 considering what equality means.

---

 ## 80\. Debug

 Most domain/application types should derive `Debug` when practical:

```
#[derive(Debug)]
struct User {
    // ...
}
```

 Do not expose secrets through `Debug`.

 For sensitive types, implement a safe debug representation that redacts\
 secrets.

---

 ## 81\. Security

 Treat security as part of code quality.

 Never hard-code:

 - Passwords.
- API keys.
- Private keys.
- Authentication tokens.
- Database credentials.

 Avoid logging secrets.

 Validate untrusted input.

 Use parameterized database queries.

 Use established cryptographic libraries rather than implementing cryptography\
 yourself.

 Keep security-sensitive code small and well-tested.

---

 ## 82\. Serialization Security

 Do not deserialize untrusted data into overly powerful types without validation.

 Validate:

 - Lengths.
- Ranges.
- Enum values.
- Resource limits.
- Nested structures.
- File paths.
- URLs.

 Be careful with deserialization of types that can trigger expensive work or\
 unexpected resource consumption.

---

 ## 83\. File and Path Handling

 Treat paths originating from users or external systems as untrusted.

 Do not assume:

```
PathBuf::from(user_input)
```

 is safe for access to a restricted directory.

 Validate and constrain filesystem access explicitly.

---

 ## 84\. Network Boundaries

 Treat all network input as untrusted.

 Validate:

 - Status codes.
- Content types.
- Payload sizes.
- Timeouts.
- Authentication.
- Response structure.

 Always configure sensible timeouts for external services.

 Avoid unbounded retries.

---

 ## 85\. Retries

 Retries must be intentional.

 Define:

 - Maximum attempts.
- Maximum total duration.
- Retryable errors.
- Backoff strategy.
- Jitter where appropriate.

 Do not retry every error.

 For example, authentication errors generally should not be blindly retried.

---

 ## 86\. Resource Limits

 Set reasonable limits for:

 - Request body size.
- File size.
- Database connections.
- Concurrent tasks.
- Queue size.
- Retry count.
- Timeout duration.

 Avoid unbounded resource consumption.

---

 ## 87\. Dead Code

 Remove dead code.

 Do not keep commented-out implementations:

```
// fn old_implementation() {
//     ...
// }
```

 Version control already stores historical implementations.

 Delete unused code unless there is a specific reason to preserve it.

---

 ## 88\. TODOs

 TODOs should be actionable.

 Bad:

```
// TODO: fix this
```

 Good:

```
// TODO(#123): Replace polling with event-driven updates.
```

 If a TODO represents important technical debt, associate it with a tracking\
 issue.

 Do not allow TODOs to become permanent substitutes for design decisions.

---

 ## 89\. Feature Flags

 Use feature flags for meaningful optional functionality.

 Avoid excessive combinations that make the project difficult to compile and\
 test.

 Every feature should have a clear purpose.

 Document non-obvious feature interactions.

---

 ## 90\. Workspace Organization

 For larger projects, use Cargo workspaces to separate coherent crates.

 Example:

```
workspace/
├── Cargo.toml
├── crates/
│   ├── domain/
│   ├── application/
│   ├── infrastructure/
│   └── api/
└── tests/
```

 Keep dependency direction intentional.

 For example:

```
api
 ↓
application
 ↓
domain
```

 Infrastructure should depend on abstractions rather than forcing domain code\
 to depend directly on infrastructure when practical.

---

 ## 91\. Dependency Direction

 Avoid circular architectural dependencies.

 Prefer:

```
domain
  ↑
application
  ↑
infrastructure
  ↑
api
```

 rather than allowing every module to depend on every other module.

 The domain should contain business concepts rather than HTTP, database, or\
 framework-specific details unless the architecture intentionally chooses\
 otherwise.

---

 ## 92\. Review Checklist

 Before submitting code, verify:

 ### Formatting

 - [ ] `cargo fmt` passes.
- [ ] No trailing whitespace.
- [ ] Standard Rust formatting is used.

 ### Compilation

 - [ ] `cargo check` passes.
- [ ] No compiler warnings.

 ### Clippy

 - [ ] Clippy passes.
- [ ] No unnecessary `#[allow]`.
- [ ] Clippy warnings have been evaluated rather than blindly suppressed.

 ### Design

 - [ ] Functions have clear responsibilities.
- [ ] Modules have clear responsibilities.
- [ ] Ownership is intentional.
- [ ] Unnecessary clones are avoided.
- [ ] Error handling is explicit.
- [ ] Public APIs are documented where appropriate.
- [ ] Abstractions are justified.

 ### Safety

 - [ ] No secrets are committed.
- [ ] Untrusted input is validated.
- [ ] Unsafe code is minimized and documented.
- [ ] External operations have appropriate timeouts/limits.

 ### Testing

 - [ ] New behavior has tests.
- [ ] Error paths are tested.
- [ ] Edge cases are tested.
- [ ] Tests are deterministic.

---

 ## 93\. Recommended Commands

 Format:

```
cargo fmt --all
```

 Check formatting:

```
cargo fmt --all -- --check
```

 Check compilation:

```
cargo check --workspace --all-targets --all-features
```

 Run Clippy:

```
cargo clippy --workspace --all-targets --all-features -- -D warnings
```

 Run tests:

```
cargo test --workspace --all-targets --all-features
```

 Run the full quality check:

```
cargo fmt --all -- --check &&
cargo check --workspace --all-targets --all-features &&
cargo clippy --workspace --all-targets --all-features -- -D warnings &&
cargo test --workspace --all-targets --all-features
```

---

 ## 94\. Definition of Clean Rust

 Code is considered clean when:

 - A new developer can understand it without extensive explanation.
- Ownership is obvious.
- Error paths are explicit.
- Invalid states are difficult to represent.
- Functions have focused responsibilities.
- Modules have clear boundaries.
- Types communicate domain concepts.
- Side effects are visible.
- Tests describe important behavior.
- Formatting is automatic.
- Clippy is used as a quality tool.
- Unsafe code is rare and justified.
- Abstractions solve real problems.
- Performance decisions are evidence-based.

 The goal is not the fewest lines of code.

 The goal is the smallest amount of complexity necessary to correctly express\
 the behavior.

---

 ## 95\. Golden Rule

 When choosing between two valid implementations, prefer the one that is:

 1. Easier to understand.
2. Harder to misuse.
3. Easier to test.
4. Easier to modify.
5. More idiomatic Rust.
6. No slower in a meaningful, measured way.

 Do not optimize for cleverness.

 Optimize for clarity.
