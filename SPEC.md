# 언어 사양서 (Draft v0.2)

> 문법은 Java/Python, 안전성 및 백엔드 설계는 Rust를 기준으로 한다.
> 본 문서에서 명시하지 않은 문법과 동작은 원칙적으로 Java를 따른다.

---

## 0. v0.1 대비 변경 사항

- 함수 반환 타입 명시 필수 (`void` 포함)
- 같은 스코프 재선언 및 바깥 지역 변수 섀도잉 금지
- `==`는 `.equals()`의 축약 (값 비교), 참조 비교는 `.isSameReferenceWith()`
- `protected` 접근 제어자 추가 (Java와 동일)
- 인터페이스 선언 문법 확정, `default` 메서드 지원
- 소멸자: `Droppable` 인터페이스의 `drop()`
- 부모 생성자 호출: Java와 동일 (`super(...)`)
- 예외 클래스 계층 및 checked exception 확정 (Java와 동일)
- 타입 인자 없는 `Dictionary` = `Dictionary[DTVariable, DTVariable]`
- `DataClass` 인터페이스 폐기 (`getter`/`setter` 수정자로 대체)
- 배열 기본 메서드 확정, 음수 인덱스, 대괄호 인덱싱, 부호 없는 인덱스 금지
- `>>>` 없음. `>>`는 피연산자 타입에 따라 산술/논리 시프트
- 참조 반환은 `this`에서 빌린 경우만 허용 (확장하지 않음, 확정)
- 사용자 정의 제네릭: 대괄호 문법 `[T]`, 와일드카드 `[?]`
- `@compiler` 기본값 확정, 엔트리 파일 전용, 크로스 컴파일 지원
- 연산자 우선순위 확정 (비트 연산이 비교보다 우선, `**`는 왼쪽 단항 `-`보다 우선)

---

## 1. 개요

### 1.1 설계 원칙
- 문법: Java와 Python을 기본으로 한다.
- 메모리 안전성: Rust의 소유권 모델을 단순화하여 채택한다.
- Null 안전성: 기본적으로 Null을 허용하지 않으며, nullable은 타입에 명시한다.
- 조건식은 반드시 Boolean이어야 한다 (truthiness 없음).
- 하나의 프론트엔드를 공유하는 세 가지 실행 방식(인터프리터, 바이트코드 VM, 네이티브 컴파일러)을 지원한다.

### 1.2 구현
- 구현 언어: Rust
- 네이티브 백엔드: LLVM IR 생성 (Rust 바인딩 사용)
- 지원 타깃: `i386`, `amd64`, `arm64`

---

## 2. 파일 구조와 지시자

### 2.1 일반 소스 파일
```
@using sdk 1
@runtimecfg(
    IntegerOverflow=error
)
```

### 2.2 엔트리 파일 (`main`이 있는 파일)
```
@using sdk 1
@runtime compiler interpreter bytecode
@compiler(
    IncludeDependencies=false
    Target=[i386, amd64, arm64]
    EnableSoftwareEmulation=false
    MemoryManagement=ownership
)
@runtimecfg(
    IntegerOverflow=error
)

function void main(String[] args) {
}
```

### 2.3 `@using`
- 사용할 SDK와 버전을 지정한다: `@using sdk 1`.
- 한 시스템에 여러 SDK 버전을 나란히 설치할 수 있다 (14.13). 하위 호환을 위해 설치 용량을 감수하는 방식이다.
- 툴체인(`run`, `build`, `check` 등)은 프로그램의 SDK 버전이 자신의 버전과 다르면, 설치된 그 버전의 툴체인에 명령을 그대로 넘긴다. 인터프리터와 바이트코드 VM도 이렇게 프로그램이 요구하는 SDK로 실행된다.
- 요구한 SDK 버전이 설치되어 있지 않으면 컴파일 에러 (설치된 버전 목록을 함께 표시).

### 2.4 `@runtime`
- 이 프로그램이 지원하는 실행 방식을 나열한다: `compiler`, `interpreter`, `bytecode`.

### 2.5 `@compiler`
- **엔트리 파일에만 선언할 수 있다.** 다른 파일에 선언하면 컴파일 에러.
- 모든 옵션은 프로젝트 전체에 적용된다.
- 옵션 구분자는 줄바꿈 또는 쉼표.

| 옵션                      | 값                              | 기본값                 | 설명                                              |
| ------------------------- | ------------------------------- | ---------------------- | ------------------------------------------------- |
| `IncludeDependencies`     | `true` / `false`                | `false`                | 런타임(표준 라이브러리 구현 포함)을 실행 파일에 넣을지 여부 |
| `Target`                  | `i386`, `amd64`, `arm64`의 목록 | `[i386, amd64, arm64]` | 네이티브 컴파일 타깃                              |
| `EnableSoftwareEmulation` | `true` / `false`                | `false`                | 하드웨어 미지원 기능의 소프트웨어 에뮬레이션 허용 |
| `MemoryManagement`        | `ownership` / `manual`          | `ownership`            | 메모리 관리 정책                                  |

**Target 동작**
- 컴파일러는 `Target`에 나열된 모든 플랫폼용 바이너리를 생성한다 (크로스 컴파일).
- 컴파일러가 실행 중인 플랫폼이 목록에 없어도 컴파일은 가능하다.
- `EnableSoftwareEmulation`은 네이티브 컴파일에만 의미가 있다. 인터프리터와 바이트코드 VM은 항상 소프트웨어로 처리한다.
- 구현 노트: 타깃별 링크를 위해 LLVM 링커(lld)를 컴파일러와 함께 배포한다.

**IncludeDependencies 동작**
- `false`(기본값): 런타임을 실행 파일에 넣지 않는다. 실행 파일은 실행될 때 시스템에 설치된 **같은 SDK 버전**의 공유 런타임(`l2_native_rt.dll` / `libl2_native_rt.so` / `libl2_native_rt.dylib`)을 불러온다 (Python처럼 런타임이 설치된 시스템을 전제로 한다). 실행 파일은 수십 KB이고, 런타임 수정은 SDK 갱신으로 반영된다.
  - 찾는 순서: SDK 디렉터리 `<SDK 홈>/sdk/<버전>/lib/<타깃 트리플>/` → 실행 파일과 같은 디렉터리 → 시스템 검색 경로(PATH 등).
  - 찾지 못하면 설치 방법을 안내하는 메시지를 표준 에러에 출력하고 종료 코드 127로 끝난다.
  - `language-2 run --backend compiler`는 임시 실행 파일 옆에 공유 런타임을 복사해 실행하므로 SDK를 설치하지 않아도 된다.
- `true`: 런타임과 표준 라이브러리 구현을 정적 링크한 단일 실행 파일(수 MB)을 만든다. language-2가 설치되지 않은 시스템에서도 실행된다.
- 인터프리터와 바이트코드 VM은 툴체인 안에 런타임이 들어 있으므로 이 옵션과 무관하다.
- 구현 노트: Windows에서는 공유 런타임 DLL을 지연 로드(`/DELAYLOAD`)하고 시작 코드가 SDK 디렉터리에서 먼저 불러온다. Linux/macOS는 SDK 라이브러리 디렉터리와 실행 파일 디렉터리(`$ORIGIN`)를 rpath로 기록한다. 공유 런타임의 데이터(예외 플래그)는 시작할 때 받아 둔 포인터로 접근한다.

### 2.6 `@runtimecfg`
| 옵션              | 값               | 기본값  | 설명                    |
| ----------------- | ---------------- | ------- | ----------------------- |
| `IntegerOverflow` | `error` / `wrap` | `error` | 정수 오버플로 처리 정책 |

- 파일 단위로 적용된다. 각 파일의 코드는 해당 파일의 정책을 따른다.
- 세 백엔드는 동일한 정책에서 동일한 결과를 보장해야 한다.

---

## 3. 어휘 구조

### 3.1 주석
```
// 한 줄 주석
/* 여러 줄 주석 */
/**
 문서화 주석 (Javadoc 형식)
**/
```

### 3.2 문장 종결
- 줄바꿈이 문장을 종결한다.
- 세미콜론 `;`은 선택 사항이다. 한 줄에 여러 문장을 쓸 때 사용할 수 있다.
- 다음 경우 줄바꿈은 문장을 종결하지 않고 다음 줄로 이어진다:
  - 괄호 `(`, `[`, `{`가 닫히지 않은 경우
  - 줄이 이항 연산자로 끝나는 경우
  - 줄이 쉼표로 끝나는 경우
- 단, `using pkg.*`의 `*`는 줄을 잇지 않는다.
- 줄이 `.`으로 시작하면 앞 줄의 식에 이어진다 (메서드 체이닝):
```
PlatformTask t = new PlatformTask()
    .description("build")
    .windows(["cmd", "/c", "build.bat"])
    .execute()
```

### 3.3 리터럴
| 종류        | 예시                                    |
| ----------- | --------------------------------------- |
| 정수        | `0`, `42`, `-7`                         |
| 실수        | `1.0`, `3.14`                           |
| Boolean     | `true`, `false`                         |
| Null        | `Null`, `null` (동일)                   |
| 문자열      | `"text"`                                |
| raw 문자열  | `r"C:\temp\new"`, `r#"say "hi""#`       |
| 포맷 문자열 | `f"name={name}"`                        |
| Dictionary  | `{"a": "b", "c": {"d": 1}}` (JSON 호환) |

- **raw 문자열** `r"..."`: 역슬래시를 이스케이프로 해석하지 않는다. 정규식(`r"\d{3}-\d{4}"`)과 Windows 경로에 쓴다.
- 큰따옴표를 넣으려면 `#`으로 감싼다: `r#"..."#`, `r##"..."##` (닫는 따옴표 뒤에 같은 수의 `#`).
- raw 문자열은 여러 줄에 걸칠 수 있다. 줄바꿈은 `\n`으로 저장한다 (CRLF 파일의 `\r`은 버린다).

---

## 4. 타입 시스템

### 4.1 정수 타입
| 타입       | 크기       | 비고               |
| ---------- | ---------- | ------------------ |
| `Int8`     | 8bit       |                    |
| `Int16`    | 16bit      |                    |
| `Int32`    | 32bit      |                    |
| `Int64`    | 64bit      | 모든 타깃에서 지원 |
| `IntLarge` | 가변       | 임의 정밀도 정수   |
| `Int`      | = `Int32`  | 별칭               |
| `Byte`     | = `Int8`   | 별칭               |
| `UInt8`    | 8bit       |                    |
| `UInt16`   | 16bit      |                    |
| `UInt32`   | 32bit      |                    |
| `UInt64`   | 64bit      | 모든 타깃에서 지원 |
| `UInt`     | = `UInt32` | 별칭               |

- 1/2/4비트 정수 타입은 존재하지 않는다.

### 4.2 Boolean
- `Boolean`: `true` / `false`.
- 숫자 타입과 상호 변환되지 않는다.

### 4.3 부동소수점 타입
| 타입      | 크기        | 비고                                                         |
| --------- | ----------- | ------------------------------------------------------------ |
| `Float16` | 16bit       | 하드웨어 미지원 타깃에서는 `EnableSoftwareEmulation=true` 필요 |
| `Float32` | 32bit       |                                                              |
| `Float64` | 64bit       |                                                              |
| `Float`   | = `Float32` | 별칭                                                         |

- 부호 없는 부동소수점 타입은 존재하지 않는다.
- `Target`의 어느 플랫폼이라도 하드웨어로 지원하지 않는 타입을 사용하면, `EnableSoftwareEmulation=true`가 없는 한 컴파일 에러.

### 4.4 String
- 유니코드 문자열. 이동 타입 (9장 참조).
- 내부 구현은 copy-on-write.

### 4.5 배열
```
Int64[] arr = Int64.array(length = 10, length_immutable = true)  // 길이 고정, 내용 변경 가능
Int64[] arr = Int64.array()                                      // 길이 가변
Immutable Int64[] arr = ...                                      // 길이와 내용 모두 불변
```
- `length_immutable = true`: 길이만 고정 (Java 배열과 동일).
- `Immutable T[]`: 내용과 길이 모두 불변 (Python 튜플과 동일).
- 구조체 필드에는 길이가 타입에 포함된 `T[n]`을 쓸 수 있다 (10.9). `n`이 정수 리터럴이면 길이, 그 밖에는 타입 인자다.
- 배열 메서드는 13장 참조.

### 4.6 Dictionary
```
Dictionary[String, String|Int64|Dictionary[String, DTVariable]] d = {
    "a": "b",
    "n": 1,
    "d": {"x": "y"}
}

Dictionary loose = {"a": 1, "b": "text"}   // Dictionary[DTVariable, DTVariable]
```
- 타입 인자를 쓸 때는 반드시 두 개 (키, 값).
- 타입 인자를 생략하면 `Dictionary[DTVariable, DTVariable]`과 동일하다.
- JSON과 호환되는 리터럴을 사용하며, 리터럴은 선언된 타입에 대해 타입 검사된다.
- **키의 비교**: 키는 `==`와 같은 규칙으로 비교한다. 클래스·구조체·enum 값은 모든 필드가 같으면 같은 키다.
- `equals()`를 오버라이드한 클래스를 키로 쓰려면 `public function Int64 hash()`도 있어야 한다. 같은(`==`) 두 객체는 같은 해시를 돌려줘야 한다. 없으면 컴파일 에러다. 이런 클래스는 다른 키 객체의 필드로 들어갈 수 없다.

### 4.7 유니온 타입
- `A|B`: A 또는 B.

### 4.8 Nullable 타입
- `T?`: T 또는 Null.
- Null이 아닌 타입에는 Null을 대입할 수 없다.
- nullable 값은 조건식에 직접 사용할 수 없다. `x != null` 비교를 사용한다.

### 4.9 동적 타입과 타입 추론
| 키워드       | 의미                                                         |
| ------------ | ------------------------------------------------------------ |
| `DTVariable` | 동적 타입. 어떤 타입의 값이든 담을 수 있으며 런타임에 타입 태그를 가진다. |
| `STVariable` | 정적 타입 추론. 초기값의 타입으로 고정된다.                  |

```
STVariable x = 1       // Int32로 고정
DTVariable z = 1
z = "text"             // 허용
```

**타입 검사 `.isType(T)`**
```
DTVariable v = data.Json.parse(text)
if (v.isType(Dictionary[String, DTVariable])) { ... }
if (cfg["port"].isType(Int64)) { Int64 port = cfg["port"].castTo(Int64) }
v.isType(String|Int64)   v.isType(String?)   v.isType(Null)   v.isType(Int64[])
STVariable a = new Dog()
a.isType(Animal)       // true: 하위 클래스도 포함
```
- 실제 값의 런타임 타입이 `T`인지 `Boolean`으로 돌려준다. 예외를 던지지 않는다.
- `DTVariable` 값(딕셔너리나 배열의 `DTVariable` 원소 포함)과 `STVariable`로 선언한 지역 변수에만 쓸 수 있다. 그 밖의 타입에 쓰면 컴파일 에러.
- 수신자는 빌린다 (이동하지 않는다). 따라서 `cfg["key"].isType(T)`는 원소를 옮기지 않는다.
- 숫자는 변환하지 않고 정확한 타입을 비교한다: `DTVariable z = 1`은 `Int32`이므로 `z.isType(Int64)`는 `false`. JSON의 정수는 `Int64`, 그 밖의 수는 `Float64`다 (14.5).
- 클래스와 인터페이스는 `instanceof`처럼 하위 타입도 참이다. `T?`는 null 또는 `T`, `A|B`는 어느 하나, `Null`은 null만, `DTVariable`은 항상 참이다.
- 배열과 `Dictionary`는 모든 원소(키와 값)가 원소 타입에 맞을 때 참이다.

### 4.10 함수 타입
```
Function[(Int32, Float32), void] f
```
- 형식: `Function[(매개변수 타입들), 반환 타입]`

### 4.11 타입 변환
- 손실 없는 확대 변환은 암시적으로 허용한다 (Java 규칙): 예) `Int32` → `Int64`, `Int32` → `Float64`.
- 손실 가능한 축소 변환은 `.castTo(T)`로 명시한다.
```
  Int64 big = 300
  Int8 small = big.castTo(Int8)
```
- 정수 축소 변환에서 범위를 넘으면 파일의 `IntegerOverflow` 정책을 따른다.
- `DTVariable`에서 구체 타입으로의 변환은 `.castTo(T)`로 하며, 실제 값의 타입이 맞지 않으면 `ClassCastException`. 변환 전에 타입을 확인하려면 `.isType(T)`를 쓴다 (4.9).
- `castTo`와 `isType`의 인자에는 유니온 타입도 쓸 수 있다: `v.castTo(String|Int64)`.

### 4.12 제네릭
```
function T identity[T](T x) {
    return x
}

public class Box[T extends Comparable] {
    private getter T value
}

function void printAll(List[?] items) { ... }

identity[Int64](5)     // 명시적 타입 인자
identity(5)            // 타입 추론

public class Tensor[T extends Numeric = Float64] { ... }   // 기본 타입 인자
Tensor t = ...         // Tensor[Float64]
t.migrate[Int32]()     // 제네릭 메서드의 명시적 타입 인자
```
- 타입 매개변수는 대괄호로 선언한다. 함수는 이름 뒤, 클래스와 인터페이스는 이름 뒤에 둔다.
- 제약은 Java처럼 `extends`로 표기한다.
- `Numeric` 제약: 모든 내장 숫자 타입(`Int8`~`Int64`, `UInt8`~`UInt64`, `IntLarge`, `Float16`~`Float64`)이 만족한다. 클래스는 `Numeric`을 구현할 수 없다. `T extends Numeric`인 코드에서는 `T`에 산술·비교 연산자와 숫자 메서드를 쓸 수 있고, 정수 리터럴을 `T`에 대입할 수 있다 (`T zero = 0`).
- `Comparable` 제약: 숫자, `String`, `Boolean`, 그리고 `compareTo`를 가진 클래스가 만족한다.
- 기본 타입 인자 `T = Float64`: 타입 인자를 생략하면 기본값을 쓴다 (`Tensor` = `Tensor[Float64]`). 생성 시에는 명시된 인자 → 기대 타입(`Matrix[Int32] m = new Matrix(...)`) → 리터럴이 아닌 생성자 인자로부터의 추론 → 기본값 순서로 정한다. 리터럴(`[[1, 2]]`, `5`)은 기본값이 있는 타입 매개변수를 정하지 않고 그 타입에 맞춰진다.
- 제약을 만족하지 않는 타입 인자로는 인스턴스를 만들지 않는다 (컴파일 에러).
- 제네릭 메서드는 인자에서 타입을 추론하거나, `x.method[T](...)`로 명시한다. 같은 이름의 제네릭 메서드는 매개변수 개수로 구분한다.
- `[?]` 와일드카드는 이름 없는 타입 매개변수로 처리된다. `printAll(List[?] items)`는 `printAll[T](List[T] items)`와 동일하다.
- 구현은 단형화(monomorphization) 방식이다. 사용된 타입 인자마다 별도의 코드를 생성한다 (Java의 type erasure와 다름).
- 대괄호 구분 규칙:
  - 타입 위치에서 빈 대괄호 `T[]`는 배열, 내용이 있는 대괄호 `T[A, B]`는 타입 인자.
  - 식 위치에서 `x[...]`는 `x`가 제네릭 함수/타입이면 타입 인자 적용, 그 외에는 인덱싱. 이름 해석 단계에서 결정한다.

---

## 5. 변수와 불변성

### 5.1 선언
```
Int64 a = 1
Immutable String id = "x"
copied String s = "abcd"
```
- 수정자의 순서는 자유다.
- 같은 스코프에서 같은 이름을 다시 선언할 수 없다.
- 안쪽 블록에서 바깥 지역 변수와 같은 이름을 선언할 수 없다 (Java와 동일).

### 5.2 `Immutable`
- 재대입 불가, 내용 변경 불가.
- 선언 시점의 결정이 최우선이다. `Immutable String`에 `.append()` 같은 변경 메서드를 호출하면 컴파일 에러.
- `Immutable` 필드는 생성자에서 정확히 한 번 대입해야 한다 (Java `final`과 동일).
- `Immutable T?` 필드도 생성자에서 명시적으로 정확히 한 번 대입해야 한다.

### 5.3 `copied`
- 9.4절 참조.

---

## 6. 연산자

연산자 동작은 별도 명시가 없는 한 Java를 따른다.

### 6.1 산술
| 연산자 | 의미             | 비고                                                         |
| ------ | ---------------- | ------------------------------------------------------------ |
| `+`    | 덧셈             | 문자열 연결, 배열 연결(같은 타입의 새 배열) 포함             |
| `-`    | 뺄셈 / 단항 부호 |                                                              |
| `*`    | 곱셈             |                                                              |
| `/`    | 나눗셈           | 정수끼리는 0 방향 절삭 (`5 / 2 == 2`), 실수 포함 시 실수 나눗셈 |
| `%`    | 나머지           | 부호는 피제수를 따름 (`-7 % 3 == -1`)                        |
| `**`   | 거듭제곱         | 우결합. 정수 밑에 음수 지수는 `ArithmeticException`          |

- 정수 연산 오버플로는 파일의 `IntegerOverflow` 정책을 따른다 (`error`일 때 `ArithmeticException`).
- 정수 0 나누기는 `ArithmeticException`.
- 정책과 무관하게 순환 연산이 필요하면 명시적 메서드를 사용한다: `a.addWrap(b)`, `a.subWrap(b)`, `a.mulWrap(b)`.
- `String` 변수에 대한 `s = s + x`와 `s += x`는 새 문자열을 만들지 않고 제자리에 덧붙인다 (`s.append(x)`와 같다). 반복문에서 문자열을 이어 붙여도 전체 길이에 비례하는 비용만 든다.

### 6.2 비교와 동등성
| 연산자               | 의미                                     |
| -------------------- | ---------------------------------------- |
| `==`, `!=`           | 값 비교. `a == b`는 `a.equals(b)`의 축약 |
| `<`, `>`, `<=`, `>=` | 크기 비교                                |

- 클래스의 기본 `equals()`는 모든 필드를 `==`로 비교한다.
- `equals()`를 오버라이드하면 `==`도 오버라이드된 구현을 사용한다.
```
  @Override
  public function Boolean equals(&Human other) {
      return this.socialSecurity == other.socialSecurity()
  }
```
- 참조 비교: `a.isSameReferenceWith(b)`. 두 값이 같은 객체를 가리키는지 검사한다.

### 6.3 논리 (Boolean 전용, 단락 평가)
| 연산자            | 의미     |
| ----------------- | -------- |
| `and`             | 논리 AND |
| `or`              | 논리 OR  |
| `not`, `!` (전위) | 논리 NOT |

### 6.4 비트 (정수 전용)
| 연산자 | 의미          |
| ------ | ------------- |
| `&&`   | 비트 AND      |
| `\|\|` | 비트 OR       |
| `^`    | 비트 XOR      |
| `~`    | 비트 NOT      |
| `<<`   | 왼쪽 시프트   |
| `>>`   | 오른쪽 시프트 |

- **Java와 다른 점**: `&&`, `||`는 논리 연산자가 아니라 비트 연산자다. `&`, `|`는 비트 연산자로 쓰이지 않는다.
- `&&`, `||`에 Boolean 피연산자를 쓰면 컴파일 에러.
- `>>`는 부호 있는 타입에서 산술 시프트(부호 유지), 부호 없는 타입에서 논리 시프트(0 채움)로 동작한다.
- `>>>` 연산자는 존재하지 않는다. 0 채움이 필요하면 부호 없는 타입으로 변환 후 시프트한다.

### 6.5 조건 및 Null 관련
| 연산자           | 의미           | 예시                          |
| ---------------- | -------------- | ----------------------------- |
| `? :`            | 삼항           | `v = x == 10 ? a : b`         |
| `??`             | Null 기본값    | `name = input ?? "anonymous"` |
| `!` (후위, 우변) | Null 아님 단언 | `v1, v2, v3 = myFunc(...)!`   |

- 삼항의 조건은 반드시 Boolean.
- 후위 `!`는 대입의 우변 식 전체에 적용되며, 결과에 포함된 모든 nullable 값을 non-null로 단언한다. Null이면 `NullPointerException`.

### 6.6 참조 (9장 참조)
| 연산자      | 의미           |
| ----------- | -------------- |
| `&x` (전위) | 읽기 전용 참조 |
| `*x` (전위) | 변경 가능 참조 |

- 전위 위치(값이 와야 할 자리)의 `*`는 참조, 이항 위치의 `*`는 곱셈.

### 6.7 대입
`=`, `+=`, `-=`, `*=`, `/=`, `%=`, `**=`

### 6.8 우선순위 (높은 순)
| 순위 | 연산자                                 | 결합   |
| ---- | -------------------------------------- | ------ |
| 1    | 후위: 호출 `()`, 멤버 `.`, 인덱스 `[]` | 왼쪽   |
| 2    | `**`                                   | 오른쪽 |
| 3    | 전위: `!`, `~`, 단항 `-`, `&`, `*`     | 오른쪽 |
| 4    | `*`, `/`, `%`                          | 왼쪽   |
| 5    | `+`, `-`                               | 왼쪽   |
| 6    | `<<`, `>>`                             | 왼쪽   |
| 7    | `&&` (비트 AND)                        | 왼쪽   |
| 8    | `^`                                    | 왼쪽   |
| 9    | `\|\|` (비트 OR)                       | 왼쪽   |
| 10   | `<`, `>`, `<=`, `>=`, `==`, `!=`       | 왼쪽   |
| 11   | `not`                                  | 오른쪽 |
| 12   | `and`                                  | 왼쪽   |
| 13   | `or`                                   | 왼쪽   |
| 14   | `??`                                   | 오른쪽 |
| 15   | `? :`                                  | 오른쪽 |
| 16   | 대입 연산자                            | 오른쪽 |

- 비트 연산은 비교보다 먼저 계산된다 (Python, Rust 방식). `x && 1 == 0`은 `(x && 1) == 0`.
- `**`는 왼쪽의 단항 `-`보다 강하게 결합한다. `-2 ** 2 == -4`. 오른쪽 피연산자에는 단항 연산자가 올 수 있다 (`2 ** -1`).

### 6.9 연산자 오버로딩
```
public class Money {
    public function Money operator+(&Money o) { ... }                 // a + b
    public function Money operator*(Int64 k) { ... }                  // a * 3
    public static function Money operator*(Int64 k, &Money m) { ... } // 3 * a
    public function Money operator-() { ... }                         // -a
    public function Int64 operator[](Int64 x, Int64 y) { ... }        // a[x, y]
    public function void operator[]=(Int64 x, Int64 y, Int64 v) { ... } // a[x, y] = v
}
```
- 오버로딩할 수 있는 연산자: `+ - * / % **`, `&& || ^ << >>`, 단항 `-`, `~`, 인덱싱 `[]`, 인덱스 대입 `[]=`.
- `== != < > <= >=`는 오버로딩하지 않는다. `==`/`!=`는 `equals()`, 크기 비교는 `compareTo()`를 쓴다 (6.2).
- 연산자 메서드는 `public`이어야 하고 제네릭일 수 없다. 형태:
  - 이항: 인스턴스 메서드(매개변수 1개 = 오른쪽 피연산자) 또는 정적 메서드(매개변수 2개).
  - 단항 `-`, `~`: 매개변수 없는 인스턴스 메서드 또는 매개변수 1개인 정적 메서드.
  - `operator[]`: 인덱스 매개변수 1개 이상, 결과 타입 있음. `operator[]=`: 인덱스 매개변수들과 마지막 값 매개변수, `void`.
- `a op b`의 해석: 왼쪽 피연산자의 인스턴스 메서드를 먼저 찾고, 맞는 것이 없으면 두 피연산자 클래스의 정적 메서드를 찾는다 (`2.0 * m`). 오버로드 선택 규칙은 일반 메서드와 같다 (8.4). 리터럴 피연산자는 선택된 매개변수 타입에 맞춰진다.
- `+`의 한쪽이 `String`이면 항상 문자열 연결이다.
- 인스턴스 연산자 메서드는 가상 호출이다. 인터페이스도 연산자 메서드를 선언할 수 있다.
- 피연산자 전달은 매개변수 타입을 따른다: `&T`는 빌림, `T`는 소유권 이동 (9장).
- 복합 대입 `a += b`는 `a = a + b`이다. `a[i, j] += v`는 `operator[]`로 읽고 `operator[]=`로 쓴다 (인덱스는 한 번만 계산).

---

## 7. 제어 흐름

### 7.1 조건식 규칙
- `if`, `for`의 조건, 삼항의 조건은 반드시 `Boolean` 타입이어야 한다.
- `if (0)`, `if (str)`, `if (nullableValue)`는 타입 에러.
- 빈 값 검사는 명시적으로 한다: `s.length() == 0`, `s.isEmpty()`.

### 7.2 if
```
if (a == b and not c) {
} else if (d) {
} else {
}
```

### 7.3 switch
```
switch (value as v) {
    case v == 1:
        ...
    case v.startsWith(x):
        ...
        fallthrough
    default:
        ...
}
```
- `case`는 Boolean 조건식을 받는다.
- 각 `case`는 기본적으로 종료된다 (암시적 break).
- 다음 case로 이어서 실행하려면 `fallthrough`를 명시한다.
- 대상이 enum(10.10)이면 `case`에 값을 바로 쓸 수 있다. 이런 `case`만 있고 `default`가 없으면 모든 값을 다뤄야 하며, 빠진 값이나 중복된 값은 컴파일 에러다.
```
switch (direction) {
    case Direction.UP:
        y -= 1
    case Direction.DOWN:
        y += 1
}
```

### 7.4 for (while 없음)
```
for (Int counter = 0; counter < 10; counter += 1) {}   // C 스타일
for (element in arr) {}                                // for-each
for (element in Int.range(start, end, step)) {}        // 범위
for (index, element in arr.kv()) {}                    // 키-값 언패킹
for (; a == b;) {}                                     // while과 동일
for (;;) {}                                            // 무한 루프
```
- `break`, `continue` 지원.

### 7.5 예외 처리
```
public function String readFile(String path) throws IOException { ... }

try {
    String s = readFile("a.txt")
} catch (IOException e) {
    ...
} finally {
    ...
}

throw IllegalArgumentException("message")
```
- Java와 동일한 문법과 checked exception 규칙을 따른다.
- `Exception` 계열(단, `RuntimeException` 제외)은 checked exception이다. 던질 수 있는 함수는 `throws`로 선언해야 하고, 호출자는 catch하거나 자신도 `throws`로 선언해야 한다.
- `RuntimeException` 계열과 `Error` 계열은 unchecked exception이다. 선언 없이 던질 수 있다.
- 예외는 해당 스코프의 소유 객체를 해제(`drop()` 호출 포함)하며 전파된다.

### 7.6 예외 클래스 계층 (Java 계승)
```
Throwable
├── Error
│   └── OutOfMemoryError, StackOverflowError ...
└── Exception                         (checked)
    ├── IOException                   // 파일, 네트워크, 프로세스 (14.6, 14.8, 14.9)
    │   ├── FileNotFoundException     // 없는 파일 / 실행 파일
    │   └── TimeoutException          // 소켓 시간 초과
    └── RuntimeException              (unchecked)
        ├── NullPointerException       // 후위 ! 단언 실패
        ├── ArithmeticException        // 오버플로, 0 나누기, 정수 음수 지수
        ├── ClassCastException         // castTo 실패
        ├── IndexOutOfBoundsException  // 배열 범위 초과
        ├── IllegalArgumentException
        ├── IllegalStateException      // 닫힌 파일/소켓 사용, 잘못된 순서의 호출
        ├── UnsupportedOperationException
        └── CryptographyException      // 복호화 실패(잘못된 키, 변조된 데이터) (14.11)
```

---

## 8. 함수

### 8.1 선언
```
function Int64 add(Int64 a, Int64 b) {
    return a + b
}

function void log(String msg) {
    stdio.println(msg)
}
```
- 형식: `function <반환 타입> 이름(매개변수) { 본문 }`
- 반환 타입은 생략할 수 없다. 반환값이 없으면 `void`를 명시한다.

### 8.2 다중 반환
```
function (Int|Float, Int|String, Boolean?) myFunc(String[] args) { ... }

v1, v2, v3 = myFunc(args)!      // nullable 단언
v1, _, v3 = myFunc(args)!       // _로 값 버리기
```

### 8.3 인자 전달
```
Int64.array(length = 10, length_immutable = false)   // 이름 있는 인자
Int64.array(10, false)                               // 위치 인자
```
- 이름 있는 인자와 위치 인자를 한 호출에서 섞을 수 없다.
- 이름 있는 인자의 레이블은 실제 매개변수 이름 및 순서와 정확히 일치해야 한다. 다르면 컴파일 에러.
- 매개변수 기본값은 지원하지 않는다.

### 8.4 오버로딩과 오버라이딩
- Java 규칙을 따른다.
- 오버로딩 선택은 항상 컴파일 타임에 이루어진다.
- `DTVariable` 인자는 `DTVariable` 타입 매개변수에만 매칭된다. 다른 오버로드를 호출하려면 `.castTo(T)`로 명시 변환한다.

### 8.5 람다
```
Function[(Int32, Float32), void] f = (Int32 a, Float32 b) -> {
    stdio.println(f"a={a}, b={b}")
}
f.run(1, 3.0)
```
- 바깥 변수는 기본적으로 빌려서 캡처한다.
- 람다가 생성된 스코프보다 오래 살아야 하면 `move` 키워드로 소유권을 가져간다.
- `move`로 가져온 값은 함수 값이 소유하며, 함수 값이 해제될 때 함께 해제된다 (9.6). 함수 값을 `clone()`하면 가져온 값도 복제된다. 변수에 담지 않고 바로 호출한 함수 값(`make()()`)은 호출이 끝나면 해제된다.
- `move`로 가져온 숫자와 구조체(10.9)를 본문이 바꿔도, 다음 호출은 처음 가져온 값에서 다시 시작한다.
- `drop()`이 필요한 값을 본문이 밖으로 이동했다면 그 함수 값은 다시 호출할 수 없다 (`IllegalStateException`).

---

## 9. 메모리 모델

### 9.1 정책
- 기본값은 `ownership`.
- `manual`은 엔트리 파일의 `@compiler(MemoryManagement=manual)`로만 지정하며, 프로젝트 내 모든 소스 파일에 적용된다.
- 외부 라이브러리는 항상 `ownership` 모드다.

### 9.2 복사 타입과 이동 타입 (ownership 모드)
| 분류      | 타입                                                        | 대입/전달 시 |
| --------- | ----------------------------------------------------------- | ------------ |
| 복사 타입 | 모든 숫자 타입, `Boolean`                                   | 값 복사      |
| 이동 타입 | `String`, 배열, `Dictionary`, 클래스 인스턴스, `DTVariable` | 소유권 이동  |

```
String a = "hello"
String b = a            // 소유권 이동
stdio.println(a)        // 컴파일 에러: 이동된 값 사용
String c = b.clone()    // 명시적 복제
```
- `String`, 배열, `Dictionary`의 `.clone()`은 copy-on-write로 구현한다. 실제 복사는 한쪽이 수정할 때 일어난다.
- `DTVariable`은 내용물과 무관하게 이동 타입으로 취급한다.

### 9.3 참조
| 표기        | 종류           | 규칙                                      |
| ----------- | -------------- | ----------------------------------------- |
| `&T` / `&x` | 읽기 전용 참조 | 동시에 여러 개 가능                       |
| `*T` / `*x` | 변경 가능 참조 | 동시에 하나만, 읽기 전용 참조와 공존 불가 |

```
function void greet(&String name) { stdio.println(name) }
function void shout(*String name) { name.append("!") }
function void addOne(*Int64 count) { count += 1 }

String n = "Alice"
greet(&n)
shout(*n)
```
- 역참조는 자동이다. 참조는 원래 값처럼 사용한다.
- 빌림은 참조가 마지막으로 사용된 지점에서 끝난다.
- 빌려준 동안 원본은 수정, 이동, 해제할 수 없다.

### 9.4 `copied` 키워드
```
copied String s = "abcd"
String t = s              // 자동으로 s.clone()
lib.archive(s)            // 소유권 매개변수에도 복제본 전달
stdio.println(s)          // OK
```
- 해당 변수가 이동의 원천이 될 때 자동으로 `.clone()`이 삽입된다.
- 효과는 변수가 "보내는 쪽"일 때만 적용된다. `copied String s = t`에서 `t`는 평소대로 이동한다.
- 복사 타입(숫자, Boolean)에 붙이면 컴파일 에러 없이 경고를 출력하고, 컴파일 단계에서 키워드를 제거한다.
- `Immutable copied` 변수는 수정이 불가능하므로 복사 없이 데이터를 공유한다.
- `copied DTVariable`은 허용되며, 내용물이 복제 불가능한 타입이면 복사 시점에 런타임 예외.

### 9.5 참조 반환 규칙 (라이프타임 표기 없음)
- 참조는 함수 밖으로 반환하거나 필드에 저장할 수 없다.
- 유일한 예외: 메서드가 `this`에서 빌린 참조를 반환하는 것은 허용한다. 반환된 참조는 해당 객체에서 빌린 것으로 간주된다. 배열이나 Dictionary의 원소도 같다 (`return *this.items[i]`, 결과 타입 `*Item`).

```
// 허용
public function &String name() { return &this.name }

// 에러: 지역 변수 참조 반환 (댕글링)
function &String make() { String s = "hi"; return &s }

// 에러: this가 아닌 곳에서 빌린 참조 반환
function &String longer(&String a, &String b) { ... }

// 대안: 소유권 있는 값 반환
function String longer(&String a, &String b) {
    return a.length() > b.length() ? a.clone() : b.clone()
}

// 에러: 참조를 필드에 저장
class Holder { private &String ref }
```

### 9.6 자동 해제와 소멸자
- 소유자 변수가 스코프를 벗어나면 자동 해제된다.
- 해제 시 정리 작업(파일 닫기, 연결 종료 등)이 필요한 클래스는 `Droppable` 인터페이스를 구현한다.
```
  public class FileWriter implements Droppable {
      @Override
      public function void drop() {
          // 파일 닫기
      }
  }
```
- `drop()`은 객체 해제 직전에 자동 호출되며, 직접 호출할 수 없다.
- 객체가 소유한 필드들은 `drop()` 호출 이후 선언 역순으로 해제된다. `move` 람다가 소유한 값은 본문에 처음 나온 순서의 역순으로 해제된다.
- 예외로 스코프를 벗어날 때도 동일하게 해제된다.
- `Mutex`, `Channel`, `Promise`에 넣은 값은 그 객체가 소유한다 (14.16). 같은 대상을 가리키는 마지막 객체(`clone()` 포함)가 해제될 때 남아 있는 값이 해제된다.

### 9.7 manual 모드
- 이동 규칙과 빌림 검사를 하지 않는다.
- `&`, `*` 참조 표기를 사용할 수 없다.
- 객체 대입은 같은 객체를 가리키는 포인터 복사다.
- `free(x)`로 직접 해제하며, `free`는 `drop()`을 호출하고 객체가 소유한 내부 데이터까지 재귀적으로 해제한다.
- enum 값(10.10)은 프로그램 전체가 함께 쓰므로 해제되지 않는다. enum 필드를 가진 객체를 `free`해도 그 값을 계속 쓸 수 있다.
- `free`는 manual 모드에서만, `&`/`*`는 ownership 모드에서만 사용할 수 있다.
- 해제된 객체 접근 시: 인터프리터와 바이트코드 VM은 감지하여 에러를 낸다. 네이티브 코드는 정의되지 않은 동작이다.

### 9.8 manual 프로젝트에서 ownership 라이브러리 호출
| 라이브러리 매개변수 | manual 코드의 동작                                           |
| ------------------- | ------------------------------------------------------------ |
| `&T`                | 컴파일러가 포인터를 자동 전달. 객체는 여전히 호출자 책임     |
| `*T`                | 동일                                                         |
| `T` (소유권)        | 라이브러리가 소유권을 가져가 해제한다. 이후 사용/`free`는 금지 (탐지 가능한 경우 경고) |
| 반환값 `T`          | 호출자가 소유하며 `free` 책임을 진다                         |

### 9.9 스레드와 소유권
스레드(14.16)는 데이터를 공유하지 않는다. 값은 소유권을 넘겨서 다른 스레드로 보낸다.

- **경계를 넘는 값**: `Thread.start`와 `Promise.run`에 넘긴 람다(캡처한 값 포함), `Channel.send`로 보낸 값, `Mutex`에 넣은 값, `Promise`의 결과, 다른 스레드로 다시 던져지는 예외.
- 경계를 넘는 값은 이동한다 (보낸 쪽에서 더 쓸 수 없다). 런타임은 이 시점에 값이 다른 변수와 함께 쓰고 있던 부분(복제 후 아직 수정하지 않은 copy-on-write 데이터, manual 모드의 별칭 등)을 실제로 복사한다. 따라서 두 스레드가 같은 데이터를 동시에 만지는 일은 없고, 프로그램에서 관찰되는 동작은 이동과 같다.
- **공유되는 객체**: `Thread`, `Promise`, `Channel`, `Mutex`, `AtomicInt64`와 운영체제 자원(파일, 소켓, 프로세스 등)은 복사되지 않고 같은 대상을 가리킨다. 이 객체들의 `clone()`도 같은 대상을 가리키는 핸들을 하나 더 만든다. 자원에 대한 각 연산은 원자적이다.
- **보낼 수 없는 것**: 참조(`&T`, `*T`). 스레드 람다가 바깥 변수를 빌려서 캡처하면 컴파일 에러이고, `move` 람다로 소유권을 가져가야 한다. 람다 리터럴이 아닌 함수 값이 빌린 캡처를 가지고 있으면 시작할 때 `IllegalArgumentException`.
- **정적 필드**:
  - `Immutable` 정적 필드는 모든 스레드에서 읽을 수 있다. 각 스레드는 시작할 때 그 값의 사본을 받는다 (공유되는 객체는 같은 대상을 가리킨다). 스레드끼리 상태를 나누려면 `Immutable` 정적 필드에 `Mutex`, `AtomicInt64`, `Channel`을 담는다.
  - 그 밖의 정적 필드는 메인 스레드 전용이다. 다른 스레드에서 읽거나 쓰면 `IllegalStateException`.
- manual 모드에도 같은 규칙이 적용된다. 보낸 객체에 다른 별칭이 있었다면 받는 쪽은 그 사본을 받으며, 보낸 쪽의 별칭은 원래 객체를 계속 가리킨다.

---

## 10. 클래스와 인터페이스

### 10.1 클래스 선언
```
public class Human extends Animal implements Entity, MovingEntity {

    public  static              Immutable String id = "animal.mammal.Human"
    private setter.chain getter           String name
    private setter.chain getter           Int64 age
    private              getter Immutable Int64 socialSecurity
    private                     Immutable String race
    private setter.nochain                String? eyeColor

    public Human(String name, Int64 age, Int64 socialSecurity) {
        super(name)
        this.name = name
        this.age = age
        this.socialSecurity = socialSecurity
        this.race = "Someone"
    }

    @Override
    public function Int64 hello() { ... }
}
```

### 10.2 상속
- 클래스는 단일 상속만 지원한다 (`extends` 하나).
- 인터페이스는 여러 개 구현할 수 있다 (`implements A, B`).

**추상 클래스**
```
public abstract class Entity {
    protected Vec2 pos = Vec2(0.0, 0.0)
    public abstract function void update(Float32 dt)      // 본문 없음
    public function Vec2 position() { return pos }
}
```
- Java와 같다. 추상 클래스는 직접 만들 수 없고, 추상이 아닌 하위 클래스는 모든 추상 메서드를 구현해야 한다.
- 추상 메서드는 추상 클래스에만 둘 수 있으며 `static`, `private`, 제네릭일 수 없다. 추상 클래스는 인터페이스 메서드의 구현을 하위 클래스로 미룰 수 있다.
- `abstract`, `struct`, `enum`, `extern`은 선언 위치에서만 키워드다. 변수나 필드 이름으로 계속 쓸 수 있다.
- 부모 생성자 호출은 Java와 동일하게 생성자 첫 문장에서 `super(...)`로 한다.
- 두 인터페이스가 같은 시그니처의 `default` 메서드를 가지면, 클래스에서 명시적으로 해결하지 않는 한 컴파일 에러.
- 오버라이드하는 메서드는 반환 타입을 하위 클래스(또는 하위 인터페이스) 타입으로 좁힐 수 있다 (공변 반환 타입, Java와 동일). 예) `Tensor.round()`는 `Tensor[T]`, `Matrix.round()`는 `Matrix[T]`.
```
  // 특정 인터페이스의 구현에 위임
  @Override
  public function Int64 hello() = origin Entity

  // 특정 상위 구현 호출
  super(Entity).hello()
```

### 10.3 인터페이스 선언
```
public interface MovingEntity extends Entity {
    public function void move(Int64 dx, Int64 dy)

    public default function Boolean canMove() {
        return true
    }
}
```
- Java와 동일하다. 인터페이스는 여러 인터페이스를 `extends`할 수 있다.
- `default` 메서드로 기본 구현을 제공할 수 있다.

### 10.4 생성자
- Java 방식: 클래스 이름으로 선언한다 (`public Human(...)`). 반환 타입을 쓰지 않는다.
- 객체 생성은 `new Human(...)` 또는 `Human(...)`이다 (`new`는 선택). `new` 뒤에는 클래스 이름만 올 수 있고, 패키지 경로와 타입 인자를 쓸 수 있다: `new linear.Matrix(2, 2)`, `new Box[Int64](5)`. 인터페이스와 내장 타입은 `new`로 만들 수 없다.
- 생성자 종료 시점에 모든 non-null 필드가 초기화되어 있어야 한다. 아니면 컴파일 에러.
- nullable 필드는 대입하지 않으면 Null로 초기화된다.
- `Immutable` 필드는 정확히 한 번 대입해야 한다 (nullable 포함).

### 10.5 수정자
- 접근 제어: `public`, `protected`, `private` (Java와 동일)
- 기타: `static`, `Immutable`, `copied`
- 접근자 자동 생성: `getter`, `setter.chain`, `setter.nochain`
- 수정자의 순서는 자유다.

### 10.6 자동 생성 접근자
| 수정자           | 생성 메서드   | 동작                                                         |
| ---------------- | ------------- | ------------------------------------------------------------ |
| `getter`         | `name()`      | 복사 타입 필드는 값 복사 반환, 이동 타입 필드는 `&T` 참조 반환 |
| `setter.chain`   | `name(value)` | 값의 소유권을 가져가 대입하고, 체이닝을 위해 자기 자신을 반환 |
| `setter.nochain` | `name(value)` | 값의 소유권을 가져가 대입하고, `void` 반환                   |

```
alice.name("Alice").age(31)
Int64 a = alice.age()                 // 복사
&String n = alice.name()              // alice에서 빌림
String owned = alice.name().clone()   // 소유권 있는 복제본
```
- `setter`와 `Immutable`을 함께 쓰면 컴파일 에러.

**체이닝 메서드**
- 자기 클래스에 대한 변경 가능 참조 `*C`를 반환하는 메서드는 체이닝 메서드다. 본문에서 `return this`로 자기 자신을 돌려준다. `setter.chain` 접근자도 체이닝 메서드다.
- 체이닝 메서드를 **임시 객체**(변수나 필드가 아닌 값, 예: `new C()`나 다른 체이닝 호출의 결과)에 호출하면, 결과는 그 객체 자체(소유권 있는 값)다. 그래서 빌더 체인의 결과를 변수에 담을 수 있다.
- 변수에 호출하면 그 변수에서 빌린 `*C`를 돌려준다 (`alice.name("A").age(3)`).
```
public class Task {
    private setter.chain String name = ""
    public function *Task run() { ...; return this }
}
Task t = new Task().name("job").run()      // t는 그 임시 객체를 소유한다
```

### 10.7 `toString` 프로토콜
```
public class Point3 extends Point {
    @Override
    public function String toString() { return "Point3 of " + super.toString() }
}
```
- 모든 값은 `toString()`(별칭 `string()`)을 가진다. 클래스의 기본 형식은 `Name(field=value, ...)`, 예외는 `Name: message`이다.
- 클래스는 `public function String toString()`을 선언해 형식을 바꾼다. 상위 클래스에 없더라도 `@Override`를 붙일 수 있다 (Java의 `Object.toString`과 동일). 인자 없는 `toString`이 `String`이 아닌 타입을 반환하면 컴파일 에러.
- 오버라이드는 동적으로 선택되며, `stdio.println`, 문자열 연결, f-string, 포맷 지정자(11.1), 컨테이너 안의 값 출력, 잡히지 않은 예외 메시지에 모두 쓰인다.
- `super.toString()`: 상위 클래스의 구현을 호출한다. 상위 클래스들에 구현이 없으면 기본 형식 `Name(field=value, ...)`을 돌려준다.

### 10.8 JSON 필드 (`json[...]`)
필드의 JSON 변환 여부를 getter/setter처럼 필드 수정자로 지정한다.
```
public class User {
    private json["user_name", encode, decode] String name = ""   // JSON 이름 "user_name"
    private json[encode, decode] Int64 age = 0                  // 이름 생략: 필드 이름 "age"
    private json[encode, decode] Address? address = null        // json[...] 필드가 있는 클래스
    private json["created", encode] String createdAt = ""       // 쓰기만 (decode 안 함)
    private json["password", decode] String secret = ""         // 읽기만 (encode 안 함)
    private Int64 visits = 0                                    // JSON과 무관
    public User() {}
}

String text = user.toJson()                  // {"user_name":"Ann","age":31,...}, toJson(2): 들여쓰기
User u = data.Json.decode[User](text)        // JSON 텍스트 → 객체
User[] us = data.Json.decode[User[]](text)   // 배열, Dictionary[String, User], Nullable 등도 가능
User v = data.Json.convert[User](&parsed)    // 이미 파싱한 DTVariable → 객체
```
- 형식: `json["이름", encode, decode]`. 이름은 생략할 수 있고(필드 이름 사용), `encode`와 `decode` 중 하나 이상이 있어야 한다 (둘 다 없으면 컴파일 에러).
  - `encode`: 객체를 JSON으로 바꿀 때(`toJson`, `Json.stringify`) 이 필드를 포함한다.
  - `decode`: JSON에서 객체를 만들 때(`Json.decode`, `Json.convert`) 이 필드를 채운다.
  - 하나만 있으면 다른 방향은 하지 않는다. `json[...]`이 없는 필드는 어느 방향에도 쓰이지 않는다.
- 접근 제어와 무관하다 (`private` 필드도 지정할 수 있다). 상속받은 `json[...]` 필드도 포함되며, 같은 JSON 이름을 두 필드가 쓰면 컴파일 에러.
- 디코딩: 매개변수 없는 생성자로 객체를 만든 뒤(접근 제어 무관), JSON에 있는 키의 `decode` 필드만 대입한다. 없는 키는 생성자가 정한 값을 유지하고, JSON의 모르는 키는 무시한다.
  - `decode` 필드가 있는 클래스에 매개변수 없는 생성자가 없으면 컴파일 에러. `Immutable` 필드는 `decode`할 수 없다 (컴파일 에러).
  - 값은 필드 타입으로 검사하며 변환한다: 정수 범위, 소수부가 있는 수를 정수로 읽기, 문자열/숫자 불일치, `null`을 non-null 필드에 넣기 등은 `IllegalArgumentException`이며 메시지에 위치가 들어간다 (`User.tags[0]: expected String, found a number`).
  - 필드 타입: 숫자, `String`, `Boolean`, `IntLarge`, 배열, `Dictionary`(키는 String 또는 정수), 튜플, Nullable, 유니온, `decode` 필드가 있는 클래스와 구조체, enum, `DTVariable`(값 그대로). 인터페이스와 함수 타입은 디코딩할 수 없다.
- 인코딩: `encode` 필드를 선언 순서대로(상위 클래스 필드 먼저) JSON 객체로 쓴다. 필드 값 안의 객체도 같은 규칙으로 쓰며, `encode` 필드가 없는 클래스의 객체는 `IllegalArgumentException`. 서로를 참조하는 객체는 깊이 제한(256)에서 `IllegalArgumentException`.
- **구조체**(10.9): 클래스와 같이 `json[...]`을 붙인 필드만 변환한다. JSON에 없는 필드는 초기값이나 0을 가지며, `T[n]` 필드는 길이가 `n`인 배열만 읽는다. `game`의 `Vec2`, `Rect`, `Color`는 모든 필드를 변환한다 (`{"x":1.0,"y":2.0}`).
- **enum**(10.10): 따로 지정하지 않아도 이름 문자열로 변환한다 (`Direction.UP` ↔ `"UP"`). 읽을 때 대소문자를 구분하며, 없는 이름이나 숫자는 `IllegalArgumentException`이다. 값의 이름을 바꾸면 전에 저장한 JSON을 읽을 수 없고, 순서나 숫자 값은 바꿔도 된다.
- **유니온**(4.7): 적힌 순서대로 시도해 처음 맞는 타입으로 읽는다. JSON에 없는 필드와 모르는 키는 오류가 아니므로, 클래스가 여럿이면 JSON 객체는 보통 첫 클래스가 된다. `String`은 모든 문자열에 맞으므로 enum은 `String`보다 앞에 적는다.
- `Json.decode[T]`에서 `T`(또는 그 원소 타입)가 `decode` 필드가 없는 클래스이면 컴파일 에러.
- 구현 노트: 컴파일러가 클래스마다 인코딩/디코딩 함수를 생성하고 런타임은 `toString`처럼 클래스 정보로 이를 호출한다.

### 10.9 구조체 `struct`
```
public struct Vec2 {
    public Float32 x
    public Float32 y
    public function Vec2 operator+(&Vec2 o) { return Vec2(x + o.x, y + o.y) }
}

public struct Tile {
    public Int32 kind = 7
    public UInt8[4] rgba          // 길이 4로 고정된 배열
}

Vec2 a = Vec2(1.0, 2.0)
Vec2 b = a                        // 복사. a는 계속 쓸 수 있다
b.x += 3.0                        // a.x는 그대로 1.0
Tile t = Tile()                   // kind=7, rgba=[0, 0, 0, 0]
```
- **값 타입**이다. 대입, 인자 전달, 반환, 필드나 배열에서 꺼내기가 모두 복사다. `*Vec2`로 넘기면 원본을 바꿀 수 있다. manual 모드에서도 같다.
- 필드 타입: 숫자(`IntLarge` 제외), `Boolean`, enum, 다른 구조체, 이들의 nullable, 고정 길이 배열 `T[n]`. 자기 자신은 담을 수 없다.
- `T[n]` 필드는 항상 길이가 `n`이다. 다른 길이의 배열을 대입하면 `IllegalArgumentException`, 길이를 바꾸는 메서드는 `UnsupportedOperationException`. `T[n]`은 구조체 필드의 타입으로만 쓸 수 있다.
- 생성자를 선언하지 않으면 필드 순서대로 받는 생성자가 생긴다. 모든 필드에 초기값이나 0에 해당하는 값이 있으면 매개변수 없는 생성자도 생긴다 (숫자 0, `false`, null, enum의 첫 값). 이때 `Vec2.array(10)`처럼 길이를 정한 배열도 만들 수 있다.
- 메서드, 정적 멤버, 연산자 오버로딩, 타입 매개변수를 가질 수 있다. 상속과 인터페이스 구현은 할 수 없다.

### 10.10 열거형 `enum`
```
public enum Direction { UP, DOWN, LEFT, RIGHT }
public enum Key: UInt8 { ESCAPE = 41, SPACE = 44, NEXT }     // NEXT = 45

Direction d = Direction.UP
d.name()                      // "UP" (toString()도 같다)
d.value()                     // 0
Direction.values()            // Direction[]
Direction.fromValue(1)        // Direction? — 없는 값이면 null
Direction.fromName("LEFT")    // Direction?
```
- 이름 뒤의 `: 정수 타입`은 값의 타입이며 기본은 `Int32`다. 값은 0부터, 또는 앞 값보다 1 크게 매겨진다. 같은 이름이나 값을 두 번 쓰면 컴파일 에러.
- 복사 타입처럼 쓴다 (이동하지 않는다). `==`로 비교하고, `<` 등은 값의 크기로 비교한다. 정수와는 비교할 수 없다.
- 새 값을 만들 수 없고 상속할 수 없다. `switch`에서의 사용은 7.3을 참고한다.

---

## 11. 문자열

### 11.1 포맷팅
```
String s = f"my name is {name}, x={xLocation.format(-1, 3)}"
String t = "Hello %str%, you have %number% messages".format(name, count)
```
- 처리 순서: f-string 보간 → `.format()` 치환.
- `.format()`은 원본 리터럴에 있던 `%...%` 자리만 치환한다. f-string으로 보간된 값 안의 `%str%`는 치환되지 않는다 (주입 방지).
- `.formatWithInjection()`: 보간된 결과 전체에서 자리표시자를 치환한다 (주입을 의도적으로 허용).

**포맷 지정자** (Python의 format specification mini-language)
```
f"{pi:.2f}"           // 3.14
f"{pi:>10.3f}"        // "     3.142"
f"{1234567.891:,.2f}" // 1,234,567.89
f"{255:#x} {255:08b}" // 0xff 11111111
f"{0.256:.1%}"        // 25.6%
f"{name:^10}"         // 가운데 정렬
f"{x:{width}.{prec}f}"// 지정자 안의 중첩 필드
f"{x=}"  f"{x = :.3f}" // 디버그 형식: "x=123.456"
f"{s!r}"              // 변환: !r (따옴표 붙은 형식), !s (표시 형식)
"Total: %amount:.2f% for %name%".format(19.5, "Kim")
```
- 형식: `[[fill]align][sign][z][#][0][width][grouping][.precision][type]`
  - align `<` `>` `^` `=`, sign `+` `-` 공백, `z`(음수 0을 양수로), `#`(대체 형식: `0x` 접두사 등), `0`(0 채움), grouping `,` `_`.
  - type: 정수 `d b o x X c n`, 실수 `f F e E g G n %`, 문자열 `s`. 정수에 실수 type을 쓰면 실수로 변환한다.
- f-string 필드: `{식}`, `{식:지정자}`, `{식!r}`, `{식!s:지정자}`, `{식=}`. 지정자에는 `{식}` 필드를 중첩할 수 있다. 최상위의 `:`가 지정자를 시작하므로, 삼항 연산자는 `? :`의 짝이 맞으면 그대로 쓸 수 있고 그 외에는 괄호로 감싼다.
- `.format()` 자리표시자: `%이름%` 또는 `%이름:지정자%` (지정자에 `%`는 쓸 수 없으므로 `%` type은 f-string에서만 쓴다).
- Python과 다른 점: type 없이 정밀도도 없으면 이 언어의 기본 표시 형식을 쓴다 (`1.0E10`, `NaN`, `true`). `Boolean`은 숫자 type(`d` 등)을 줄 때만 숫자(1/0)로 형식화된다.
- 리터럴 지정자는 컴파일 시 문법과 값 타입을 검사한다 (`f"{1.5:d}"`는 컴파일 에러). 실행 중 만들어진 지정자가 잘못되면 `IllegalArgumentException`.

### 11.2 정적 멤버
| 멤버                                                 | 설명                        |
| ---------------------------------------------------- | --------------------------- |
| `String.random(pattern)`                             | 정규식 전체에 맞는 무작위 문자열 (14.15) |
| `String.random(pattern, minLength, maxLength)`       | 길이가 `[min, max]`인 무작위 문자열 |
| `String.array(length = x, length_immutable = false)` | 배열 생성                   |
| `String.array()`                                     | 가변 길이 배열 생성         |

### 11.3 인스턴스 메서드
| 메서드                                             | 설명                              | 변경 |
| -------------------------------------------------- | --------------------------------- | ---- |
| `.format(a, b, ...)`                               | `%str%`, `%number%` 순서대로 치환 |      |
| `.formatWithInjection(a, b, ...)`                  | 주입 허용 치환                    |      |
| `.randomize(pattern)`                              | 같은 길이의, 패턴에 맞는 무작위 문자열로 변경 | 변경 |
| `.matches(pattern)`                                | 문자열 전체가 정규식에 맞는지     |      |
| `.containsMatch(pattern)`                          | 정규식에 맞는 부분이 있는지       |      |
| `.findAll(pattern)`                                | 맞는 부분들 (`String[]`)          |      |
| `.replaceRegex(pattern, replacement)`              | 맞는 부분을 모두 치환 (`$1`, `$name`) |  |
| `.splitRegex(pattern)`                             | 맞는 부분을 구분자로 분할         |      |
| `.replace(a, b, limit, reverse)`                   | 치환                              |      |
| `.substring(a, b)`                                 | 부분 문자열                       |      |
| `.startsWith(a)` / `.endsWith(a)` / `.contains(a)` | 검사                              |      |
| `.length()`                                        | 길이                              |      |
| `.isEmpty()`                                       | 빈 문자열 여부                    |      |
| `.parse(type)`                                     | 타입 변환                         |      |
| `.characters()`                                    | `String[]` 반환                   |      |
| `.split(splitter, max)`                            | 분할                              |      |
| `.append(a)` / `.prepend(a)`                       | 앞/뒤에 추가                      | 변경 |
| `.equals(other)`                                   | 값 비교 (`==`와 동일)             |      |
| `.clone()`                                         | 복제 (copy-on-write)              |      |
| `.encode()` / `.encode(encoding)`                  | 텍스트를 `Bytes`로 (기본 UTF-8, 14.5) |      |
| `.toJson()`                                        | JSON 문자열 표현 (14.5)           |      |

- 변경 메서드는 `Immutable String`에 호출할 수 없다.

**정규식으로 만드는 무작위 문자열** (`String.random`, `.randomize`)
```
String.random(r"[A-Z]{3}-\d{4}")       // "QKD-0381": 패턴 전체에 맞는 문자열
String.random("[a-f0-9]", 32, 32)       // 길이 32의 16진 문자열
String token = "        "
token.randomize("[A-Za-z0-9]")          // 원래 길이(8)를 유지
String phone = "000-0000"
phone.randomize(r"\d{3}-\d{4}")
```
- 패턴은 14.15의 정규식 문법이다. 결과는 항상 패턴 **전체**에 맞는다. 길이는 문자 수다.
- 가능한 길이 중 하나를 고른 뒤(길이를 지정하면 그 범위 안에서), 선택지(`|`), 반복 횟수, 문자를 고르게 무작위로 고른다. 반복은 정확히 요청 길이가 되도록 나뉜다.
- 한 문자만 맞는 패턴(`"[a-z0-9]"`, `"\w"`)에 길이를 주면 그 패턴을 길이만큼 반복한다.
- 길이를 주지 않으면 `*`, `+`, `{n,}` 같은 무한 반복은 최소 길이보다 최대 16자까지 늘어난다.
- 넓은 문자 클래스(`.`, `\w`, `[^...]` 등 256자 초과)는 그중 출력 가능한 ASCII 문자에서 고른다. 한글 등은 범위를 명시한다 (`[가-힣]`).
- 패턴으로 그 길이를 만들 수 없으면 `IllegalArgumentException` (`"ab".randomize(r"\d{3}")`). 리터럴 패턴의 문법 오류는 컴파일 에러.
- 난수는 프로그램의 기본 생성기를 쓰므로 `L2_SEED`로 재현할 수 있다. 역참조와 전후방 탐색(`Regex.fancy` 전용 문법)은 쓸 수 없다.

---

## 12. 숫자 타입 멤버

### 12.1 정적 멤버
| 멤버                                                        | 설명                                               |
| ----------------------------------------------------------- | -------------------------------------------------- |
| `MAX` / `MIN`                                               | 각 타입의 최댓값/최솟값 (부호 없는 타입의 MIN은 0) |
| `.array(length = x, length_immutable = false)` / `.array()` | 배열 생성                                          |
| `Int.max(a, b, ...)` / `Int.min(a, b, ...)`                 | `Int` 클래스 전용, 모든 숫자 타입 인자 허용        |
| `.random(start, end)`                                       | 시작 포함, 끝 미포함 무작위 값                     |
| `.range(start, end, step)`                                  | 범위                                               |
| `T.fromBytes(&bytes)` / `T.fromBytes(&bytes, order)`        | 바이트에서 숫자로 (14.5)                           |

### 12.2 인스턴스 메서드
| 메서드                                        | 설명                                     |
| --------------------------------------------- | ---------------------------------------- |
| `.randomize(start, end)`                      | 무작위 값으로 변경                       |
| `.format(whole, decimal)`                     | 정수부/소수부 자릿수 포맷, `-1`은 무제한 |
| `.round()` / `.ceil()` / `.floor()`           | 정수 단위로 반올림 / 올림 / 내림          |
| `.round(d)` / `.ceil(d)` / `.floor(d)`        | 소수점 `d`자리 단위 (`0`: 정수, `1`: 0.1, `2`: 0.01, 음수 `-2`: 100) |
| `.round(w, d)` / `.ceil(w, d)` / `.floor(w, d)` | 정수부는 `10^w` 단위, 소수부는 `10^-d` 단위로 각각 처리 |
| `.abs()`                                      | 절댓값 (오버플로는 파일 정책을 따름)      |
| `.string()`                                   | 문자열 변환                              |
| `.castTo(T)`                                  | 명시적 타입 변환                         |
| `.addWrap(b)` / `.subWrap(b)` / `.mulWrap(b)` | 정책 무관 순환 연산                      |
| `.toBytes()` / `.toBytes(order)`              | 타입 크기의 바이트 (`"big"` 기본 / `"little"`, 14.5) |

**반올림 규칙**
```
Float64 x = 123.456
x.round()       // 123.0
x.round(1)      // 123.5
x.round(2, 1)   // 100.5   (123 -> 100, 0.456 -> 0.5)
x.ceil(2, 1)    // 200.5
x.floor(2, 1)   // 100.4
2.675.round(2)  // 2.68    (값의 가장 짧은 십진 표현 기준)
```
- 결과 타입은 수신 값의 타입과 같다.
- `round`는 0.5에서 0에서 먼 쪽으로 반올림한다 (`2.5 -> 3`, `-2.5 -> -3`). `ceil`은 +∞ 쪽, `floor`는 -∞ 쪽.
- 실수는 값을 다시 읽었을 때 같은 값이 되는 가장 짧은 십진 표현을 기준으로 처리하므로 `2.675.round(2)`는 `2.68`이다.
- `(w, d)` 형태는 정수부와 소수부를 독립적으로 처리한 뒤 더한다. 소수부가 올림되어 1이 되면 정수부에 더해진다 (`6.67.round(1, 0)` = `10 + 1` = `11.0`).
- `(w, d)`에서 `w`, `d`가 음수이면 `IllegalArgumentException`. 인자는 최대 2개.
- 정수 타입에서는 정수부 자릿수(`10^w`, 또는 음수 `d`)만 의미가 있다. 결과가 타입 범위를 넘으면 파일의 `IntegerOverflow` 정책을 따른다 (`error`일 때 `ArithmeticException`).

### 12.3 수학 함수
숫자의 메서드로 제공한다. 같은 함수가 `math.Math`의 정적 함수로도 있다 (14.14). 이름은 줄이지 않고 쓴다.

| 메서드                                   | 설명                                            | 결과 타입 |
| ---------------------------------------- | ----------------------------------------------- | --------- |
| `.squareRoot()`                          | 제곱근 √x                                       | 실수      |
| `.cubeRoot()`                            | 세제곱근 ∛x                                     | 실수      |
| `.powerOf(y)`                            | x의 y제곱 (`2.0.powerOf(10.0)` = 1024.0)        | 실수      |
| `.exponential()`                         | e의 x제곱                                       | 실수      |
| `.logarithm()`                           | 자연로그 ln x                                   | 실수      |
| `.logarithm(base)`                       | 밑이 `base`인 로그                              | 실수      |
| `.logarithmBase2()` / `.logarithmBase10()` | 밑이 2 / 10인 로그                            | 실수      |
| `.sine()` / `.cosine()` / `.tangent()`   | 삼각함수 (라디안)                               | 실수      |
| `.arcSine()` / `.arcCosine()` / `.arcTangent()` | 역삼각함수 (라디안)                      | 실수      |
| `.arcTangent2(x)`                        | 점 (x, y)의 각도 (y가 수신자), -π..π            | 실수      |
| `.hyperbolicSine()` / `.hyperbolicCosine()` / `.hyperbolicTangent()` | 쌍곡선 함수 | 실수      |
| `.hypotenuse(y)`                         | √(x² + y²) (중간 오버플로 없음)                 | 실수      |
| `.toRadians()` / `.toDegrees()`          | 도 ↔ 라디안                                     | 실수      |
| `.sign()`                                | 부호: -1, 0, 1 (실수는 -1.0, ±0.0, 1.0, NaN)    | 같은 타입 |
| `.clamp(min, max)`                       | `min..max` 범위로 자르기                        | 같은 타입 |
| `.truncate()`                            | 0 쪽으로 버림 (실수)                            | 같은 타입 |
| `.isNaN()` / `.isInfinite()` / `.isFinite()` | 특수 값 검사 (정수는 항상 유한)             | Boolean   |
| `.greatestCommonDivisor(b)`              | 최대공약수 (정수 전용)                          | 같은 타입 |
| `.leastCommonMultiple(b)`                | 최소공배수 (정수 전용)                          | 같은 타입 |
| `.integerSquareRoot()`                   | ⌊√x⌋ (정수 전용)                                | 같은 타입 |
| `.modularPower(e, m)`                    | xᵉ mod m (정수 전용, `IntLarge`도 빠르게)      | 같은 타입 |

- "실수" 결과: 수신자가 `Float16`/`Float32`/`Float64`이면 그 타입, 정수이면 `Float64`. 실수 인자는 `Float64`로 받는다. `Float16`/`Float32`는 `Float64`로 계산한 뒤 해당 정밀도로 반올림한다.
- 정의역 밖의 값은 IEEE 754를 따른다: `(-1.0).squareRoot()`는 `NaN`, `0.0.logarithm()`은 `-Infinity`. 예외는 없다.
- 결과는 모든 운영체제와 세 백엔드에서 비트 단위로 같다 (순수 Rust 수학 라이브러리 `libm`). 따라서 플랫폼 C 라이브러리와 마지막 자리가 다를 수 있다 (오차 1 ulp 미만).
- 정수 함수의 결과가 타입 범위를 넘으면 파일의 `IntegerOverflow` 정책을 따른다. `integerSquareRoot`의 음수, `modularPower`의 음수 지수나 0 이하의 법은 `ArithmeticException`. `clamp`의 `min > max`는 `IllegalArgumentException`.

---

## 13. 배열과 Dictionary

### 13.1 인덱스 규칙
- 인덱스 매개변수 타입은 `Int64`다. 부호 있는 정수 타입은 확대 변환으로 전달된다.
- **부호 없는 정수 타입(`UInt8`~`UInt64`)은 인덱스로 사용할 수 없다.** 확대 변환이 가능하더라도 컴파일 에러.
- 음수 인덱스는 끝에서부터 센다. `-1`은 마지막 원소, `-2`는 마지막에서 두 번째 원소.
- 범위를 벗어나면 `IndexOutOfBoundsException`.

### 13.2 대괄호 인덱싱
```
Int64 v = arr[0]       // arr.at(0)
arr[-1] = 5            // arr.set(-1, 5)
```
- `arr[i]`는 `arr.at(i)`, `arr[i] = v`는 `arr.set(i, v)`의 축약이다.
- 다차원 인덱싱: `grid[i, j]`는 `grid[i][j]`와 같다. 배열과 Dictionary를 한 단계씩 내려가며, 대입·복합 대입(`grid[i, j] += 1`)도 같다.
- 클래스 값의 인덱싱은 남은 인덱스를 모두 `operator[]` / `operator[]=`에 넘긴다 (6.9). 예) `m[i, j]`는 `m.operator[](i, j)`.

### 13.3 배열 메서드
| 메서드                  | 설명                                         | `Immutable` | `length_immutable` |
| ----------------------- | -------------------------------------------- | ----------- | ------------------ |
| `.length()`             | 길이                                         | 허용        | 허용               |
| `.isEmpty()`            | 비어 있는지 여부                             | 허용        | 허용               |
| `.at(index)`            | 원소 접근                                    | 허용        | 허용               |
| `.first(offset)`        | 앞에서 `offset`번째 원소. `offset` 생략 시 0 | 허용        | 허용               |
| `.last(offset)`         | 뒤에서 `offset`번째 원소. `offset` 생략 시 0 | 허용        | 허용               |
| `.kv()`                 | 인덱스-값 쌍                                 | 허용        | 허용               |
| `.set(index, value)`    | 원소 대입                                    | 금지        | 허용               |
| `.fill(a, b, ...)`      | 값 채우기                                    | 금지        | 허용               |
| `.reverse()`            | 순서 뒤집기                                  | 금지        | 허용               |
| `.sort()`               | 정렬 (원소 타입이 `Comparable`이어야 함)     | 금지        | 허용               |
| `.shuffle()`            | 무작위 섞기                                  | 금지        | 허용               |
| `.insert(index, value)` | 삽입                                         | 금지        | 금지               |
| `.remove(index)`        | 제거하고 그 값을 소유권과 함께 반환          | 금지        | 금지               |
| `.equals(other)`        | 값 비교 (`==`와 동일)                        | 허용        | 허용               |
| `.clone()`              | 복제 (copy-on-write)                         | 허용        | 허용               |
| `.add(v)` / `.append(v)` / `.push(v)` | 끝에 추가 (세 이름은 같다)     | 금지        | 금지               |
| `.addAll(&other)`       | 다른 배열의 원소를 끝에 추가 (복제)          | 금지        | 금지               |
| `.pop()`                | 마지막 원소를 제거하고 소유권과 함께 반환    | 금지        | 금지               |
| `.clear()`              | 모두 제거                                    | 금지        | 금지               |
| `.swap(i, j)`           | 두 원소 교환                                 | 금지        | 허용               |
| `.sortBy(cmp)`          | 비교 함수로 안정 정렬                        | 금지        | 허용               |
| `.slice(from)` / `.slice(from, to)` | `[from, to)` 구간의 새 배열 (음수는 끝에서부터) | 허용 | 허용      |
| `.indexOf(v)` / `.lastIndexOf(v)` | 처음 / 마지막 위치, 없으면 `-1`   | 허용        | 허용               |
| `.contains(v)`          | 포함 여부                                    | 허용        | 허용               |
| `.concat(&other)`, `a + b` | 이어 붙인 새 배열                         | 허용        | 허용               |
| `.join(sep)`            | 원소의 문자열 표현을 `sep`으로 연결 (기본 `", "`) | 허용   | 허용               |
| `.map(f)`               | 각 원소에 `f`를 적용한 새 배열               | 허용        | 허용               |
| `.filter(f)`            | `f`가 `true`인 원소만 담은 새 배열           | 허용        | 허용               |
| `.reduce(init, f)`      | `acc = f(acc, v)`를 차례로 적용한 결과       | 허용        | 허용               |
| `.forEach(f)`           | 각 원소에 `f` 실행                           | 허용        | 허용               |
| `.find(f)` / `.findIndex(f)` | `f`가 `true`인 첫 원소(`T?`) / 위치(없으면 `-1`) | 허용 | 허용          |
| `.any(f)` / `.all(f)` / `.count(f)` | 하나라도 / 모두 / 개수            | 허용        | 허용               |
| `.toJson()`             | JSON 문자열 표현 (14.5)                      | 허용        | 허용               |

**고차 메서드**
```
Int64[] xs = [5, 3, 8]
xs.map((x) -> x * 10)                      // [50, 30, 80]
xs.filter((i, x) -> i > 0 and x > 3)       // [8]   (index, value)
xs.reduce(0, (acc, x) -> acc + x)          // 16
xs.sortBy((a, b) -> b - a)                 // [8, 5, 3]
items.map((it) -> it.name.clone())         // 객체 원소는 빌려서 전달
```
- 함수는 `(value)` 또는 `(index, value)`를 받는다 (`reduce`는 `(acc, value)` 또는 `(acc, index, value)`, `sortBy`는 `(a, b)`). `index`는 `Int64`.
- 원소 전달: 매개변수 타입을 생략하면 복사 타입 원소는 값으로, 이동 타입 원소는 `&T`로 빌려서 전달한다. `&T`라고 쓰면 빌려서, `T`라고 쓰면 (이동 타입은 복제본을) 값으로 전달한다.
- `filter`, `find`, `findIndex`, `any`, `all`, `count`의 함수는 `Boolean`을 반환해야 한다. `filter`와 `find`는 이동 타입 원소의 복제본을 담는다.
- `reduce`의 누적값 타입은 `init`의 타입이다. 숫자 리터럴 `init`은 원소가 숫자면 원소 타입, 아니면 `Int64` / `Float64`가 된다.
- `sortBy`의 비교 함수는 정수(음수: `a`가 앞, 0: 같음, 양수: `b`가 앞)를 반환한다. 정렬은 안정적이다.
- 구현 노트: 숫자와 `Boolean` 배열은 원소를 박싱하지 않고 연속된 메모리에 저장한다 (`UInt8[]`는 바이트 배열). 다른 타입의 값이 들어오면 일반 표현으로 바뀌며, 프로그램에서 보이는 동작은 같다.

- `.at()`, `.first()`, `.last()`의 반환은 getter와 같은 규칙을 따른다: 복사 타입 원소는 값 복사, 이동 타입 원소는 `&T` 참조.
- `first(k)`는 `at(k)`와, `last(k)`는 `at(-1 - k)`와 같다. 예) `last()` == `at(-1)`, `last(1)` == `at(-2)`.
- `first`, `last`에 음수 오프셋을 넘기면 `IndexOutOfBoundsException`.
- `index`, `offset` 매개변수는 13.1절의 인덱스 규칙을 따른다.

### 13.4 Dictionary 메서드
| 메서드      | 설명                                   |
| ----------- | -------------------------------------- |
| `.kv()`     | 키-값 쌍                               |
| `.merge(d)` | 다른 Dictionary 병합 (Python `update`) |

---

## 14. 모듈과 표준 입출력

### 14.1 import
```
using stdio as stdio
using lib.ping as p                 // 모듈: p.ping(...), 모듈의 클래스
using math.linear.Matrix as Matrix  // 모듈 math/linear/Matrix.l2 — 별칭은 그 클래스도 가리킨다
using lib.ping.Shared               // 모듈 lib/ping.l2 안의 클래스 Shared만: Shared
using lib.ping.Shared as S          // 위와 같고 이름은 S
using math.linear.* as linear       // 패키지 별칭: linear.Matrix
using math.linear as linear         // 위와 같음
using math.linear.*                 // 패키지의 타입을 단순 이름으로: Matrix, Vector
using math.linear                   // 위와 같음 (별칭 없는 패키지)
```
- 파일 최상단과 함수 스코프 모두 허용한다. 파일 최상단을 권장한다.
- 경로 해석 순서: 모듈 파일(`a/b/C.l2`) → 패키지 디렉터리(`a/b/`) → 패키지 안의 타입(`using a.b.Type`) → 모듈 파일 안의 타입(`a/b.l2`의 `Type`). 프로젝트 파일이 표준 라이브러리보다 우선한다.
- 모듈을 가져오면 그 모듈의 함수(`별칭.f()`)와 그 모듈 패키지의 타입을 쓸 수 있다. 모듈이 자기 이름과 같은 타입을 선언하면 별칭은 그 타입의 이름이기도 하다.
- 모듈 파일 안의 타입을 가져오면(`using a.b.Type`) 그 타입의 이름(또는 별칭)만 생긴다. 모듈의 함수와 다른 타입은 가져오지 않는다. 정규 이름은 그대로 `패키지.Type`이다 (14.3). 기본 패키지의 타입은 import와 관계없이 단순 이름으로 보인다. 함수는 이렇게 가져올 수 없다 (컴파일 에러).
- `as`가 없는 모듈 import의 별칭은 경로의 마지막 부분이다. `as`가 없는 패키지 import는 패키지의 모든 타입을 단순 이름으로 가져온다.
- 순환 import는 허용한다. 컴파일러는 모든 모듈의 선언을 먼저 수집한 뒤 본문을 분석한다.
- 정적 변수 초기화가 순환 참조하는 경우만 컴파일 에러.

### 14.2 stdio
| 함수                                        | 설명                        |
| ------------------------------------------- | --------------------------- |
| `stdio.println(s)`                          | 출력 후 줄바꿈              |
| `stdio.read(prompt)`                        | 프롬프트 출력 후 한 줄 입력 |
| `stdio.replaceLine(s, lines_from_last = 0)` | 마지막에서 N번째 줄 교체    |

### 14.3 패키지와 이름 해석
- 패키지는 디렉터리다. `math/linear/Matrix.l2`의 모듈 이름은 `math.linear.Matrix`이고, 그 안의 클래스 `Matrix`의 정규 이름은 `math.linear.Matrix`이다. 엔트리 파일의 디렉터리와 프렐류드는 기본 패키지(이름 없음)다.
- 이름 있는 패키지의 모듈을 불러오면 같은 패키지의 모듈도 함께 불러오므로, 같은 패키지의 타입끼리는 import 없이 단순 이름으로 참조한다.
- 단순 타입 이름은 다음 순서로 찾는다: 명시적 import(별칭 포함) → 같은 패키지 → 가져온 패키지/모듈의 패키지 → 기본 패키지와 프렐류드.
- 가져온 패키지 중 둘 이상에 같은 이름이 있으면 그 단순 이름은 모호하다 (컴파일 에러). 정규 이름(`math.linear.Matrix`) 또는 별칭(`linear.Matrix`)으로 구분한다. 정규 이름은 import 없이도 쓸 수 있다 (해당 모듈이 로드된 경우).
- 타입 위치(`math.linear.Matrix m`), 생성(`new math.linear.Matrix(2, 2)`, `linear.Matrix(2, 2)`), 정적 멤버(`linear.Matrix.identity(3)`, `Matrix[Int32].identity(3)`) 모두에 정규 이름과 별칭을 쓸 수 있다.
- 타입 인자 없이 정적 멤버에 접근하면 기대 타입의 타입 인자, 없으면 기본 타입 인자를 쓴다 (`Matrix.identity(3)`은 `Matrix[Float64]`).

### 14.4 표준 라이브러리: `math.linear`
`Tensor[T extends Numeric = Float64]`, `Matrix[T]`(`Tensor`의 하위 클래스, 2차원), `Vector[T]`(`Tensor`의 하위 클래스, 1차원).
```
using math.linear.Matrix as Matrix
using math.linear.Vector as Vector

Matrix a = new Matrix([[1, 2], [3, 4]])
Matrix b = a * a.transpose() + 2.0 * Matrix.identity(2)
Vector x = b.solve(&new Vector([1.0, 2.0]))
Matrix[Int32] counts = a.migrate[Int32]()          // 기본: 반올림
Matrix[Float16] half = a.migrate[Float16]("ceil")  // "round" | "ceil" | "floor"
a[0, 1] = 9.5
a.forEachRow((Vector row) -> row * 2.0)
```
- 데이터는 행 우선(row-major) 1차원 배열로 저장한다. 요소 타입은 모든 내장 숫자 타입이다.
- **Tensor**: `shape()`, `rank()`, `size()`, `get(idx)`/`set(idx, v)`, `t[i, j, k]`(인덱스 1~4개 또는 `Int64[]`, 음수 인덱스 허용), `reshape`, `flatten`, `toArray`, 정적 `zeros`/`ones`/`full`; 같은 모양끼리 `+ -`, 스칼라와 `+ - * / %`, 단항 `-`, `hadamard`(요소곱), `divide`(요소 나눗셈), `pow`, `abs`, `sum`, `product`, `min`, `max`, `mean`(Float64), `map`.
- **Matrix**: `*`는 행렬 곱(행렬×행렬, 행렬×벡터), `**`는 정수 거듭제곱, `transpose`, `determinant`(Float64), `inverse`/`solve`(Float64 결과, 특이 행렬은 `ArithmeticException`), `trace`, `row`/`column`/`setRow`/`setColumn`, `rows`/`cols`/`isSquare`, 정적 `identity`/`zeros`/`ones`, `new Matrix(rows, cols)`, `new Matrix(rows, cols, values)`, `new Matrix([[...], ...])`.
- **Vector**: `dot`, `cross`(3차원), `norm`(Float64), `normalized`(Vector[Float64]), `outer`(Matrix), 행벡터×행렬 `v * m`, `new Vector(n)`, `new Vector([...])`.
- 연산 결과는 하위 클래스 타입을 유지한다 (`Matrix + Matrix`는 `Matrix`, `Matrix.round()`는 `Matrix`). 모양이 맞지 않으면 `IllegalArgumentException`. 정수 요소의 오버플로는 `ArithmeticException`.
- **요소별 반올림**: `round()`, `round(d)`, `round(w, d)`와 `ceil`, `floor`는 숫자 메서드(12.2)와 같은 규칙을 모든 요소에 적용한 새 텐서를 돌려준다.
- **요소 타입 변환** `migrate[U]()` / `migrate[U](method)`: 모든 요소를 `U`로 옮긴 새 텐서를 만든다. 넓히는 변환(`Float32 -> Float64`)은 정확하다. 좁히는 변환은 `method`에 따라 가장 가까운 값(`"round"`, 기본), 위쪽(`"ceil"`), 아래쪽(`"floor"`)의 표현 가능한 값으로 옮긴다 (실수 → 정수, `Float64 -> Float16` 등, 대소문자 무관). 범위를 넘는 정수 변환은 `ArithmeticException`, 알 수 없는 method는 `IllegalArgumentException`.
- **람다 적용** (제자리 변경): `forEachElement((T) -> T)`, `forEachElement((Int64[] index, T) -> T)`, Matrix의 `forEachElement((Int64 i, Int64 j, T) -> T)`, `forEachRow((Vector[T]) -> Vector[T])` / `forEachRow((Int64, Vector[T]) -> Vector[T])`, `forEachColumn(...)`. 행은 마지막 축을 따르는 1차원 조각, 열은 그 앞 축을 따르는 조각이다 (1차원 텐서는 한 행). 돌려준 벡터의 길이가 다르면 `IllegalArgumentException`.
- **멀티스레드**: `allowMultithreading`(기본 `false`)과 `maxWorkerThreads`(기본 `0` = 코어 수) 속성으로 제어한다 (`t.allowMultithreading(true).maxWorkerThreads(4)`). 켜면 큰 텐서(약 3만 2천 회 이상의 요소 연산)의 행렬 곱, 요소별 산술, 반올림, 타입 변환을 런타임이 여러 스레드로 나누어 계산한다. 각 결과 요소의 계산 순서가 같으므로 결과와 예외는 스레드 사용 여부와 무관하게 동일하다. 연산 결과는 왼쪽 피연산자의 설정을 물려받는다. 람다(`forEach*`, `map`)는 항상 호출한 스레드에서 순서대로 실행된다.
- `toString()`은 numpy처럼 열을 맞춘 중첩 대괄호로 출력한다. `==`는 모양과 모든 요소가 같을 때 참이다.

### 14.5 `Bytes`, 텍스트 인코딩, JSON
`Bytes`(프렐류드)는 바이트 열이다. 내부는 `UInt8[]`이며 바이트 단위로 연속 저장된다.
```
Bytes b = "héllo".encode()             // UTF-8 (기본)
String s = b.decode()                  // 올바른 UTF-8이 아니면 IllegalArgumentException
String h = b.toHex()                   // "68c3a96c6c6f"
String t = b.toBase64()                // toBase64(true): URL-safe, 패딩 없음
Bytes c = Bytes.fromHex(h) + Bytes.fromBase64(t)
Bytes k = Bytes.random(32)             // 운영체제의 보안 난수
Int32 n = 258
Bytes nb = n.toBytes()                 // 00000102 (big endian), toBytes("little")
Int32 m = Int32.fromBytes(&nb)
Dictionary[String, DTVariable] obj = {"a": [1, 2]}
String json = obj.toJson()            // toJson(2): 들여쓰기
DTVariable v = data.Json.parse(json)
```
- 방향은 항상 같다: `encode`는 `String` → `Bytes`, `decode`는 `Bytes` → `String`. 이진 데이터(암호문, 해시 등)를 텍스트로 나타낼 때는 `toHex()` / `toBase64()`를 쓴다.
- 인코딩: `"utf-8"`, `"utf-16le"`, `"utf-16be"`, `"ascii"`, `"latin-1"` (대소문자, `-` 무시). 표현할 수 없는 문자나 잘못된 바이트는 `IllegalArgumentException`.
- `Bytes` 메서드: `length`, `isEmpty`, `b[i]`, `b[i] = v`, `+`, `slice`, `append`, `indexOf`, `decode`, `toHex`, `toBase64`, `toArray`, `equalsConstantTime`(비밀 값 비교용), `==`(내용 비교), 정적 `zeros`, `fromHex`, `fromBase64`, `random`.
- `toBytes` / `fromBytes`: 타입 크기만큼의 2의 보수(정수) 또는 IEEE 754(실수) 표현. `IntLarge`는 최소 길이 2의 보수. `fromBytes`의 길이가 맞지 않으면 `IllegalArgumentException`.
- JSON: 객체 → `Dictionary[String, DTVariable]`, 배열 → `DTVariable[]`, 정수 → `Int64`(넘치면 `IntLarge`), 그 밖의 수 → `Float64`, `null` → `Null`. `toJson`은 문자열, 숫자, `Boolean`, 배열, `Dictionary`, 튜플, `json[encode]` 필드가 있는 객체(10.8)를 지원하며, NaN/무한대는 `IllegalArgumentException`. `data.Json.stringify(&v)` / `stringify(&v, indent)`도 같다.
- 타입이 있는 값으로 읽기: `data.Json.decode[T](text)`, `data.Json.convert[T](&value)` (10.8).

### 14.6 `system`: 프로세스, 셸, 플랫폼별 작업
```
using system.*

ShellResult r = System.shell("dir *.txt | sort")   // 문자열: 플랫폼 셸(cmd.exe, /bin/sh)이 해석
ShellResult a = System.shell(["git", "status"])    // 배열: 셸 없이 프로그램과 인자를 그대로 실행
System.shell(["make"], true)                        // 출력을 콘솔에도 보여 준다
r.exitCode()  r.stdout()  r.stderr()  r.isSuccess()

System.sleep(500)          // 밀리초 (Thread.sleep과 같다), System.sleep(&Duration)
System.env("PATH")         // String?, setEnv / removeEnv / envAll
System.os()                // "windows", "mac", "linux", ...  arch(), cpuCount(), pid()
System.exit(0)             // 출력을 비우고 종료
Threads.main.exit(0)       // 같다, Threads.main.kill(1)은 출력을 비우지 않고 즉시 종료
```
- **셸 주입**: 문자열 하나를 넘기면 셸이 해석하므로 파이프, 리다이렉션, 와일드카드를 쓸 수 있지만 문자열에 끼워 넣은 값이 명령으로 해석될 수 있다. 외부 입력은 배열 형태로 넘긴다.
- 실행할 프로그램이 없으면 `FileNotFoundException`. 명령의 실패는 예외가 아니라 0이 아닌 `exitCode()`다.

**PlatformTask**: 운영체제별로 다른 명령이나 동작을 하나의 작업으로 기술한다.
```
PlatformTask task = new PlatformTask()
    .description("My task")                         // 선택
    .id("my-task")                                  // 선택
    .windows(["cmd", "/c", "dir"])                  // 프로그램과 인자 (셸 없음)
    .mac(["ls", "-l"])
    .linux(["ls", "-l"])
    .otherOS((&Platform p) -> {                     // 그 밖의 운영체제
        switch (p) {
            case p.systemName == "freebsd":
                p.shell(["ls", "-l"])
            default:
                Threads.main.exit(1)
        }
    })
    .printToConsole(true)                           // 실행 중 출력도 보여 준다 (기본 false)
    .execute()                                      // 명령을 시작하고 바로 반환
task.wait()
Int64 code = task.exitCode()
String out = task.stdout()
String err = task.stderr()

new PlatformTask().windows(() -> { ... }).mac(() -> { ... }).linux(() -> { ... }).execute()
```
- `windows`, `mac`, `linux`는 명령(`String[]`) 또는 동작(`Function[(), void]`)을 받는다. `windowsPowerShell([...])`은 단어들을 이어 `powershell -Command`로 실행하며 `windows()`와 함께 쓰면 `IllegalStateException`.
- 현재 운영체제에 해당하는 것이 없으면 `otherOS`의 동작을 실행한다. 그 안에서 `p.shell(...)`로 실행한 마지막 명령의 결과가 작업의 결과가 된다. 아무것도 없으면 `UnsupportedOperationException`.
- 명령은 `execute()`에서 시작되어 백그라운드에서 실행되고, `wait()` / `exitCode()` / `stdout()` / `stderr()`가 끝날 때까지 기다린다. `isDone()`, `kill()`. 동작(람다)은 `execute()` 안에서 실행된다.
- `executePromise(&Promise[Int64] promise)`는 `execute()`처럼 작업을 시작하고, 끝나면 `promise`를 종료 코드로 완료한다. 결과는 `promise.await()`로 받는다 (14.16). 동작(람다)은 `executePromise` 안에서 실행되고, 돌아올 때 `promise`는 이미 완료되어 있다.
- `Platform`: `systemName`, `family`(`"windows"` / `"unix"`), `architecture`, `isWindows()`, `isMac()`, `isLinux()`, `isUnix()`, `shell(...)`.
- `Threads`와 `Thread`는 14.16에 있다. `Threads.main.exit(code)`와 `kill(code)`는 모든 스레드를 끝낸다.

**Process**: 함께 실행되는 프로그램. `wait()` 말고는 아무것도 기다리지 않는다.
```
Process p = Process.start(["sort"])          // start(명령, 작업 폴더)
p.write("b\na\n")   p.closeInput()
Bytes now = p.read()                         // 지금까지 나온 표준 출력, 없으면 빈 Bytes
p.isAlive()   p.hasOutput()   p.wait()   p.kill()
```
- `readError()`, `hasErrorOutput()`은 표준 오류에 대한 것이다. 마지막 `Process` 객체가 해제되면 프로그램도 끝난다. `detach()`하면 계속 실행된다.
- 이 프로그램 자신의 표준 입출력을 바이트로: `System.writeOutput(&Bytes)`, `System.takeInput()`(기다리지 않는다), `System.inputEnded()`.
- `System.program()`은 `run`으로 실행한 소스 파일의 경로(컴파일된 프로그램은 null), `System.executable()`은 실행 파일의 경로다.

### 14.7 `time`: 시간과 날짜
```
using time.*
Duration d = Duration.ofMinutes(2) + Duration.ofMillis(1500)   // "2m1.5s"
Instant t0 = Instant.now()                  // 단조 시계
Duration took = t0.elapsed()
DateTime now = DateTime.now()               // 지역 시간, DateTime.utcNow()
DateTime t = DateTime.of(2026, 10, 7, 9, 30, 0)
DateTime u = DateTime.parse("2026-10-07T09:30:00+09:00")   // ISO-8601
DateTime v = DateTime.parse("07/10/2026 23:59", "dd/MM/yyyy HH:mm")
t.format("EEEE, MMMM d, yyyy h:mm a")       // "Wednesday, October 7, 2026 9:30 AM"
t.plusMonths(1)  t.plusDays(3)  t + d  u - t  t.toUtc()  t.withOffset(3600)
```
- `Duration`: 나노초 정밀도. `of*` / `to*`(`toMillis`, `toSeconds` 등 절삭), `asSeconds()`(실수), `+ - * /`, 비교, `toString()`은 `1h2m3.5s`, `1.5ms`, `250µs` 형식.
- `Instant`: 경과 시간 측정용 단조 시계. 프로그램 실행 안에서만 의미가 있다.
- `DateTime`: 밀리초 정밀도의 날짜와 시각 + 고정 UTC 오프셋. 지역 시간의 오프셋은 운영체제의 시간대 규칙을 따른다. 그레고리력을 모든 연도에 적용한다. 필드: `year`, `month`(1~12), `day`, `hour`, `minute`, `second`, `millisecond`, `dayOfWeek`(1=월요일), `dayOfYear`, `epochMillis`, `offsetSeconds`. `==`는 같은 순간인지 비교한다.
- 형식 패턴: `yyyy yy MMMM MMM MM M dd d HH H hh h mm m ss s SSS a EEEE EEE XXX xxx Z`, 작은따옴표 안은 글자 그대로. 잘못된 날짜나 형식은 `IllegalArgumentException`. 오프셋이 없는 텍스트는 지역 시간이다.
- `sleep`은 `System.sleep` / `Thread.sleep`에 있다 (14.6).

**IANA 시간대**
```
DateTime t = DateTime.ofZone(2026, 10, 7, 21, 5, 0, "Asia/Seoul")   // 2026-10-07T21:05:00.000+09:00[Asia/Seoul]
DateTime ny = t.inZone("America/New_York")                          // 같은 순간, 08:05 EDT
DateTime.now("Europe/Paris")   DateTime.ofEpochMillis(0, "Asia/Kolkata")
ny.zone()  ny.zoneAbbreviation()  ny.format("yyyy-MM-dd HH:mm zzz (VV)")
DateTime.parse("2026-10-07T12:00:00+09:00[Asia/Seoul]")
DateTime.parse("2026-07-01 09:00", "yyyy-MM-dd HH:mm", "Europe/Paris")
TimeZone.local()  TimeZone.available()  TimeZone.isValid("Asia/Seoul")
TimeZone.offsetSeconds("America/Los_Angeles", &t)  TimeZone.abbreviation("Europe/Berlin", &t)
```
- `DateTime`은 IANA 시간대를 갖거나(`now()`, `of()`, `ofZone()`, `inZone()`, `toLocal()`, 시간대가 있는 텍스트), 고정 오프셋을 갖는다(`ofOffset()`, `withOffset()`, `toUtc()`, 오프셋만 있는 텍스트). `zone()`은 시간대 이름 또는 `null`.
- 시간대가 있으면 그 시간대의 규칙(서머타임 포함)으로 순간마다 오프셋이 정해진다.
  - `plus(Duration)`, `+ Duration`: 정확한 시간을 더한다. 서머타임 전환을 지나면 벽시계가 1시간 다르게 움직인다.
  - `plusDays`, `plusMonths`, `plusYears`: 같은 벽시계 시각의 다른 날짜. 전환일을 지나면 실제 간격은 23시간 또는 25시간이다.
  - 존재하지 않는 시각(시계가 앞으로 가는 구간, 예: 뉴욕 2026-03-08 02:30)은 그 간격만큼 뒤로 옮긴다(03:30 EDT). 두 번 나타나는 시각(시계가 뒤로 가는 구간)은 이른 쪽 오프셋을 쓴다. Java의 `ZonedDateTime`과 같다.
- `toString()`: 시간대가 있으면 `2026-10-07T21:05:00.000+09:00[Asia/Seoul]`처럼 끝에 시간대를 붙인다. `parse(text)`는 이 형식도 읽는다.
- 패턴 문자 `VV`는 시간대 이름(시간대가 없으면 오프셋), `zzz`/`z`는 약어(`KST`, `EDT`; 시간대가 없으면 `UTC+09:00`).
- 알 수 없는 시간대 이름은 `IllegalArgumentException`.
- 시간대 규칙 데이터: Linux/macOS는 운영체제의 zoneinfo 데이터베이스(운영체제 업데이트로 갱신), Windows는 런타임에 포함된 데이터를 쓴다.

### 14.8 `io`: 파일, 디렉터리, 경로
```
using io.*
String text = File.readText("notes.txt")          // readLines, readBytes
File.writeText("out.txt", "hello\n")              // appendText, writeLines, writeBytes, appendBytes
File f = File.open("log.txt", "a")                // "r" | "w" | "a" | "rw"
f.writeLine("started")
for (String? line = f.readLine(); line != null; line = f.readLine()) { ... }
f.close()                                         // 마지막 참조가 사라질 때도 닫힌다
Directory.create("build/out")  Directory.list(".")  Directory.walk("src")  Directory.delete("tmp", true)
Path.join("dir", "a.txt")  Path.extension("a.tar.gz")  Path.absolute(".")  Path.normalize("a/../b")
```
- 열린 파일: `read(n)`, `readAll()`, `readText()`, `readLine()`, `write(&Bytes)`, `write(String)`, `writeLine`, `seek(pos)`(음수는 끝에서부터), `position()`, `length()`, `flush()`, `close()`, `isOpen()`. 닫힌 파일을 쓰면 `IllegalStateException`.
- 정적 메서드: `File.exists/size/lastModified/delete/copy/move`, `Directory.exists/current/setCurrent/temp/home`, `Path.parent/fileName/stem/extension/separator/exists/isFile/isDirectory`.
- 없는 파일은 `FileNotFoundException`, 그 밖의 실패는 `IOException`.
- 파일, 소켓, 난수 생성기 같은 자원 객체를 `.clone()`하면 같은 운영체제 자원을 공유한다.

### 14.9 `net`: TCP, UDP, HTTP
```
using net.*
TcpServer server = new TcpServer("127.0.0.1", 8080)   // new TcpServer(0): 빈 포트, server.port()
TcpSocket client = new TcpSocket("example.com", 80)   // (host, port, timeoutMillis)
client.writeLine("hello")   client.readLine()   client.read(1024)   client.readAll()
TcpSocket conn = server.accept()
UdpSocket u = new UdpSocket()     u.send("ping", "127.0.0.1", 9000)     UdpPacket p = u.receive(1500)
HttpResponse r = Http.get("https://example.com/")
r.status()  r.header("content-type")  r.text()  r.json()  r.body()
Http.post(url, "text")  Http.postJson(url, &value)  Http.request("PUT", url, headers, body, timeoutMillis)
```
- 읽기와 쓰기는 블로킹이다. `setTimeout(ms)` 후 시간이 지나면 `TimeoutException`. 연결 실패는 `IOException`.
- HTTP 클라이언트는 `http://`와 `https://`(TLS)를 지원하고 리다이렉트를 5번까지 따라간다. 404, 500 같은 상태는 예외가 아니라 응답이다. 헤더 이름은 소문자.
- 여러 연결을 동시에 처리하려면 연결마다 스레드를 시작한다 (14.16): `TcpSocket conn = server.accept()` 후 `Thread.start(move () -> serve(conn))`.

### 14.10 `math.Random`
```
using math.Random as Random
Random r = new Random()            // 운영체제 난수로 시드: 예측 불가
Random t = new Random(seed=42)     // 같은 수열을 반복 (테스트, 시뮬레이션)
r.nextInt(10)  r.nextInt(-5, 5)  r.nextInt64()  r.nextFloat()  r.nextFloat(1.0, 2.0)
r.nextBoolean()  r.nextGaussian()  r.nextBytes(16)  r.choose(["a", "b"])  r.shuffle(*arr)
```
- ChaCha20 생성기를 쓴다. 시드를 준 생성기는 시드를 아는 사람에게 예측 가능하므로 키와 비밀 값에는 `new Random()` 또는 `Bytes.random(n)`을 쓴다.

### 14.11 `crypto`: 해시, 대칭/비대칭 암호화
```
using crypto.*
HashDigest d = new HashDigest(algorithm="SHA-512")
String hex = d.digest("data").toHex()           // digest(&Bytes), hexDigest(...), update/finish, hmac(key, data)

SymmetricCryptography c = new SymmetricCryptography(algorithm="AES-256")
String sealed = c.encrypt(plain="secret", key="my-secret-key")         // base64 텍스트
String opened = c.decrypt(encrypted=sealed, key="my-secret-key")
Bytes box = c.encrypt(plain=data, key=keyBytes, salt=saltBytes)        // 이진 데이터, salt는 선택

AsymmetricCryptography ac = new AsymmetricCryptography(algorithm="RSA")
Random r = new Random()
pk, sk = ac.deriveKeySet(random=&r)             // 또는 deriveKeySet()
Bytes enc = ac.encrypt(plain="hi".encode(), key=&pk)
String txt = ac.decrypt(encrypted=enc, key=&sk).decode()
Bytes sig = ac.sign(data, key=&sk)      Boolean ok = ac.verify(data, sig, key=&pk)
String pem = pk.toPem()                  PublicKey.fromPem(pem), PrivateKey.fromPem(...)
```
- 해시: SHA-224/256/384/512, SHA3-224/256/384/512, 그리고 옛 형식 호환용 MD5, SHA-1 (보안 용도로는 쓰지 않는다).
- 대칭 암호: `AES-128`, `AES-192`, `AES-256`(GCM 모드), `ChaCha20-Poly1305`. 모두 인증 암호화(AEAD)이며 메시지마다 새 난수 nonce를 쓴다. 키가 틀리거나 데이터가 바뀌면 `CryptographyException`.
- 키: 기본(`keyDerivation("pbkdf2")`)은 `key`를 비밀번호로 보고 PBKDF2-HMAC-SHA256(`iterations`, 기본 600000)과 salt로 실제 키를 만든다. salt를 주지 않으면 16바이트 난수를 쓴다. salt와 반복 횟수는 출력에 함께 저장되므로 복호화에는 키만 있으면 된다. `keyDerivation("none")`이면 `key`를 그대로 쓰며 길이가 `keySize()`와 같아야 한다 (`generateKey()`).
- 출력 형식: `"L2C"`, 버전, 알고리즘, 키 유도 방식, 반복 횟수, salt, nonce, 암호문과 태그. nonce 앞의 헤더 전체가 인증된다.
- 비대칭: RSA (`"RSA"` = 3072비트, `"RSA-2048"`, `"RSA-3072"`, `"RSA-4096"`). 암호화는 OAEP-SHA256 (한 번에 키 바이트 수 - 66 바이트까지: 큰 데이터는 대칭 키를 암호화한다), 서명은 PSS-SHA256. 키는 PEM(PKCS#8, SPKI, PKCS#1)으로 저장하고 읽는다. 시드를 준 `Random`으로 만든 키는 재현 가능하므로 테스트에만 쓴다.
- 텍스트 오버로드: `encrypt(String, ...)`는 UTF-8로 암호화한 결과를 base64 텍스트로, `decrypt(String, ...)`는 그 반대로 처리한다. 암호문은 올바른 UTF-8이 아니므로 `.decode()` 대신 base64나 hex로 다룬다.
- `KeyDerivation.pbkdf2(...)`, `KeyDerivation.hkdf(...)`: 키 유도 함수를 직접 쓴다.
- 구현 노트: RustCrypto 크레이트(`sha2`, `sha3`, `aes-gcm`, `chacha20poly1305`, `rsa` 등)를 감싼다.

### 14.12 `data.collections`
```
using data.collections.*
Set[String] s = new Set[String](["a", "b"])      // add, remove, contains, union(+), difference(-), intersection
Queue[Int64] q = new Queue[Int64]()              // enqueue, dequeue, peek
Deque[Int64] d = new Deque[Int64]()              // pushFront, pushBack, popFront, popBack, peekFront, peekBack
PriorityQueue[Int64] p = new PriorityQueue[Int64]()               // 작은 값 먼저
PriorityQueue[Job] j = new PriorityQueue[Job]((&Job a, &Job b) -> a.priority - b.priority)
```
- 모두 `length`, `isEmpty`, `clear`, `toArray`(PriorityQueue는 `toSortedArray`), `toString`을 가진다. 빈 컬렉션에서 꺼내면 `IllegalStateException`.
- `Set`은 삽입 순서를 유지한다. 문자열, 숫자, `Boolean`은 값으로, 객체는 동일성으로 구별한다.
- `Queue`와 `Deque`의 추가/제거, `PriorityQueue`의 `add`/`poll`(이진 힙, O(log n))은 상각 상수 시간이다. `peek`류는 이동 타입 원소의 복제본을 돌려준다.
- 리스트는 따로 없다: 배열이 가변 길이 리스트다 (13.3).

### 14.13 SDK 설치
```
language-2 sdk install     // 이 툴체인과 런타임을 SDK <버전>으로 설치
language-2 sdk list        // 설치된 SDK 버전
language-2 sdk path        // SDK 홈
```
- SDK 홈: `$L2_HOME`, 기본값은 Windows `%LOCALAPPDATA%\language-2`, 그 밖에서는 `~/.language-2`.
- 구조: `<홈>/sdk/<버전>/bin/language-2`(툴체인), `<홈>/sdk/<버전>/lib/<타깃 트리플>/`(정적·공유 런타임). 여러 버전이 나란히 설치된다.
- 툴체인은 프로그램의 `@using sdk N`에 맞는 설치된 툴체인으로 명령을 넘기고 (2.3), `IncludeDependencies=false`로 만든 실행 파일은 해당 버전의 공유 런타임을 불러온다 (2.5).

### 14.14 `math.Math`
```
using math.Math as Math
Math.PI  Math.E  Math.TAU  Math.INFINITY  Math.NOT_A_NUMBER
Math.squareRoot(2.0)  Math.powerOf(2.0, 0.5)  Math.logarithm(8.0, 2.0)  Math.arcTangent2(1.0, 1.0)
Math.hypotenuse(3.0, 4.0)  Math.minimum(a, b)  Math.maximum(a, b)  Math.absolute(x)
```
- 12.3의 숫자 메서드를 `Float64` 정적 함수로도 제공한다 (`Math.sine(x)`는 `x.sine()`과 같다).
- 상수: `PI`(π), `E`(자연로그의 밑), `TAU`(2π), `INFINITY`, `NOT_A_NUMBER`.

### 14.15 `text.Regex`: 정규식
```
using text.Regex as Regex
Regex date = new Regex(r"(?<year>\d{4})-(?<month>\d{2})-(\d{2})")
Match? m = date.find("due 2026-10-07")
m!.text()  m!.start()  m!.end()  m!.group(3)  m!.group("year")  m!.groups()
date.test(s)  date.matchesAll(s)  date.findAll(s)  date.find(s, from)
date.replace(s, "$month/$3/$year")  date.replaceFirst(s, "...")
date.replace(s, (&Match d) -> d.group("year")!)        // 함수로 치환
new Regex(r"\s*,\s*").split("a , b,c")                 // ["a", "b", "c"], split(s, limit)
new Regex("hello", "i")                                 // 플래그
Regex.fancy(r"\b(\w+) \1\b")                           // 역참조, 전후방 탐색
Regex.escape("1+1=2?")                                  // "1\+1=2\?"
"2026-10-07".matches(r"\d{4}-\d{2}-\d{2}")              // String 메서드 (11.3)
```
- **두 엔진**
  - `new Regex(...)`: 선형 시간 엔진. 매칭 시간이 텍스트 길이에 비례함을 보장하므로, 신뢰할 수 없는 패턴이나 입력으로 프로그램을 멈추게 할 수 없다(ReDoS 불가). 역참조와 전후방 탐색은 지원하지 않는다.
  - `Regex.fancy(...)`: 백트래킹 엔진. 역참조(`\1`, `\k<name>`), 전방/후방 탐색(`(?=...)`, `(?!...)`, `(?<=...)`, `(?<!...)`)을 지원한다. 최악의 경우 시간이 지수적으로 늘 수 있으므로 신뢰할 수 있는 패턴에 쓴다.
- 문법: Perl/Rust 계열. 문자 클래스, `\d \w \s \b`, 수량자(`* + ? {n,m}`, 게으른 `*?`), 이름 있는 그룹 `(?<name>...)`, 비캡처 그룹 `(?:...)`, 인라인 플래그 `(?i)`. 유니코드를 기본으로 지원한다 (`\w`는 한글도 포함).
- 플래그(두 번째 인자): `i` 대소문자 무시, `m` `^`/`$`가 줄 단위, `s` `.`이 줄바꿈에도 맞음, `x` 패턴의 공백과 `#` 주석 무시.
- 위치(`start`, `end`, `find(s, from)`)는 String 메서드와 같은 **문자 단위** 인덱스다.
- 치환 문자열: `$1`, `$name`, `${name}`, `$$`(달러 기호). `replace`는 모두, `replaceFirst`는 처음 하나를 바꾼다.
- `Match`: `text()`, `start()`, `end()`, `group(i)`(0은 전체), `group(name)`, `groups()`, `groupCount()`, `groupStart(i)`, `groupEnd(i)`. 참여하지 않은 그룹은 `null`.
- 잘못된 패턴은 `IllegalArgumentException`. 리터럴 패턴(`new Regex("...")`, `Regex.fancy("...")`, String의 정규식 메서드)은 컴파일할 때 검사한다. 선형 엔진에 역참조를 쓰면 `Regex.fancy`를 쓰라는 메시지가 나온다.
- String 메서드(`matches`, `containsMatch`, `findAll`, `replaceRegex`, `splitRegex`)는 선형 엔진을 쓰며, 컴파일된 패턴을 내부적으로 캐시한다.

### 14.16 `system`: 스레드, Promise, 채널, 뮤텍스
스레드는 운영체제 스레드다. 스레드 사이의 값 전달 규칙은 9.9를 따른다.
```
using system.*

Thread t = Thread.start(move () -> { work() })        // Thread.start("worker", move () -> ...)
t.join()                                              // 끝날 때까지 기다린다
Boolean done = t.join(500)                            // 최대 500ms, 끝났으면 true
t.isAlive()   t.id()   t.name()   Threads.current()   Threads.count()

Promise[Int64] p = Promise.run(move () -> compute())  // 새 스레드에서 계산
Int64 v = p.await()                                   // 결과, 또는 계산 중 던져진 예외를 다시 던진다

Channel[String] ch = new Channel[String]()            // new Channel[String](16): 용량 16
Channel[String] tx = ch.clone()                       // 같은 채널
Thread.start(move () -> { tx.send("hello")  tx.close() })
for (String? m = ch.receive(); m != null; m = ch.receive()) { stdio.println(m!) }

public static Immutable Mutex[Int64[]] log = new Mutex[Int64[]](Int64.array())
log.lock((*Int64[] xs) -> { xs.add(1) })              // 람다가 도는 동안 잠근다
Int64[] snapshot = log.get()                          // 복제본

public static Immutable AtomicInt64 hits = new AtomicInt64(0)
hits.increment()   hits.add(5)   hits.get()   hits.set(0)   hits.compareAndSet(0, 1)
```
- **Thread**
  - `Thread.start(body)`, `Thread.start(&String name, body)`: `body`(`Function[(), void]`)를 새 스레드에서 실행하고 바로 돌아온다. 이름을 주지 않으면 `"Thread-<id>"`이다. 메인 스레드의 id는 0, 새 스레드는 1부터 차례로 받는다.
  - `join()`은 끝날 때까지, `join(millis)`는 최대 `millis` 밀리초 기다린다. `isAlive()`, `id()`, `name()`, `isMain()`.
  - `sleep(ms)`은 호출한 스레드를 멈춘다 (`System.sleep`과 같다). `exit(code)`와 `kill(code)`는 어느 스레드에서 부르든 프로그램 전체를 끝낸다.
  - `Threads.main`은 메인 스레드, `Threads.current()`는 호출한 스레드, `Threads.count()`는 살아 있는 스레드 수(메인 포함)다.
  - 스레드에서 잡히지 않은 예외는 표준 오류에 `Exception in thread "<name>" <예외>`로 출력되고, 그 스레드만 끝난다. `join()`은 예외를 던지지 않는다. 결과나 예외가 필요하면 `Promise`를 쓴다.
  - `main`이 끝나면 프로그램은 살아 있는 모든 스레드가 끝날 때까지 기다린 뒤 종료한다. 종료 코드는 `main`이 정한다.
- **Promise[T]**: 나중에 끝나는 계산의 결과.
  - `Promise.run(body)`: `body`(`Function[(), T]`)를 새 스레드에서 실행한다. 타입 인자는 기대 타입에서 정해진다 (`Promise[Int64] p = Promise.run(...)`).
  - `new Promise[T]()`는 직접 완료하는 Promise다. `complete(T)`로 결과를, `fail(Throwable)`로 예외를 정한다. 이미 완료된 Promise에 다시 하면 `IllegalStateException`이고 넘긴 값은 해제된다.
  - `await()`는 완료될 때까지 기다려 결과를 돌려준다 (이동 타입은 복제본). 실패했으면 그 예외를 다시 던진다. `await(millis)`는 시간 안에 끝나지 않으면 `TimeoutException`.
  - `wait()`는 완료될 때까지 기다리기만 한다. `isDone()`, `isFailed()`.
- **Channel[T]**: 스레드 사이의 선입선출 큐.
  - `new Channel[T]()`는 용량 제한이 없고, `new Channel[T](capacity)`(1 이상)는 가득 차면 `send`가 자리가 날 때까지 기다린다.
  - `send(T)`: 값을 보낸다 (소유권 이동). 닫힌 채널이면 `IllegalStateException`이고 값은 해제된다. 받지 않고 남은 값은 채널이 해제될 때 보낸 순서로 해제된다.
  - `receive()`: 값이 올 때까지 기다린다. 채널이 닫히고 비었으면 `null`. `tryReceive()`는 기다리지 않고, 지금 값이 없으면 `null`. `receive(millis)`는 시간 안에 값이 없으면 `null`.
  - `close()`: 더 보낼 수 없게 한다. 이미 들어간 값은 계속 받을 수 있다. `isClosed()`, `length()`.
  - `T`가 nullable이면 `null` 메시지와 "닫힘"을 구별할 수 없으므로 `isClosed()`로 확인한다.
- **Mutex[T]**: 한 번에 한 스레드만 값을 만질 수 있게 한다.
  - `new Mutex[T](value)`는 값의 소유권을 가져간다.
  - `lock(action)`: 잠금을 얻을 때까지 기다린 뒤 `action`(`Function[(*T), void]`)에 값의 변경 가능 참조를 넘긴다. 참조는 람다 밖으로 나갈 수 없으므로(9.5), 람다가 끝나면 (예외로 끝나도) 반드시 잠금이 풀린다.
  - `get()`은 값의 복제본, `set(T)`는 값을 바꾼다. 둘 다 잠금 안에서 일어난다. `set`으로 바뀐 원래 값은 새 값이 들어간 뒤 잠금 밖에서 해제된다.
  - 같은 스레드가 `lock` 안에서 같은 뮤텍스를 다시 잠그면 교착 대신 `IllegalStateException`.
- **AtomicInt64**: 잠금 없는 정수. `get()`, `set(v)`, `add(delta)`(새 값을 돌려준다), `increment()`, `decrement()`, `getAndSet(v)`, `compareAndSet(expected, v)`(바꿨으면 `true`). 오버플로는 감싼다 (2의 보수).
- 표준 출력은 한 번의 `println`/`print` 단위로 섞이지 않는다.
- 세 백엔드(인터프리터, VM, 네이티브)가 같은 운영체제 스레드 모델을 쓴다. 스레드 사이의 실행 순서는 정해지지 않으므로, 차분 테스트는 순서가 정해진 출력(`join`, `await`, 채널 순서 등)만 비교한다.

### 14.17 `system.Shared`, `system.Weak`: 공유 소유권
```
using system.*

Shared[Texture] a = new Shared[Texture](new Texture("hero.png"))
Shared[Texture] b = a.copyReference()        // 같은 객체, 소유자가 하나 더 생긴다
Shared[Texture] c = a.clone()                // 내용이 같은 새 객체
Int64 w = a.width()                          // 안쪽 멤버를 바로 읽는다
draw(a.get())                                // &Texture로 넘기기

b.edit((*Texture t) -> { t.scale = 2.0 })    // 변경은 edit 안에서만
b.scale = 3.0                                // 컴파일 에러
```
| 쓰는 방법             | 뜻                                        |
| --------------------- | ----------------------------------------- |
| `b = a`               | 소유권 이동                               |
| `b = a.copyReference()` | 같은 객체를 함께 소유                   |
| `b = a.clone()`       | 독립된 복사                               |
- 마지막 소유자가 해제될 때 값이 해제되고 `drop()`이 불린다.
- **변경**: 필드 대입과 배열·문자열의 변경 메서드는 `edit(action)`에 넘긴 람다 안에서만 할 수 있다. `edit`이 끝나기 전에 같은 값을 다른 참조로 쓰면 `IllegalStateException`. 메서드가 안에서 자기 필드를 바꾸는지는 검사하지 않는다 (`&T` 참조와 같다).
- `Shared`를 필드로 가진 객체를 `clone()`하면 그 필드는 같은 객체를 계속 공유한다.
- `a.isSameReferenceWith(b)`는 같은 객체인지, `==`는 값이 같은지 비교한다.
- `copied` 변수로 선언할 수 없다 (대입할 때마다 전체가 복제되므로 컴파일 에러).
- **Weak**: `a.weakReference()`는 값을 살려 두지 않는 참조 `Weak[T]`다. `get()`은 `Shared[T]?`이며, 값이 이미 해제되었으면 null이다. 부모와 자식이 서로를 가리킬 때 한쪽을 `Weak`로 두지 않으면 해제되지 않는다.
- 한 스레드에 속한다. 다른 스레드로 보내면 `IllegalArgumentException`이며, 스레드 사이에는 `Mutex`를 쓴다.
- `copyReference()`는 이미 참조처럼 동작하는 `Thread`, `Promise`, `Channel`, `Mutex`, `AtomicInt64`에도 있다. 이 타입들의 `clone()`과 같다.

### 14.18 `game`: 창, 입력, 2D 그리기, 소리
SDL 3.4 이상이 시스템이나 실행 파일 옆에 있어야 한다. 없으면 `Window`를 만들 때 `IllegalStateException`.
```
using game.*

function void main() {
    Window win = new Window("Demo", 800, 600)
    Texture hero = Texture.load("hero.png")
    Vec2 pos = Vec2(100.0, 100.0)
    for (; win.isOpen();) {
        Float32 dt = win.beginFrame()                 // 입력 처리, 지난 시간(초, 최대 0.25)
        if (win.input().isDown(Key.RIGHT)) { pos.x += 200.0 * dt }
        win.clear(Color.BLACK)
        win.draw(hero, pos)
        win.endFrame()                                // 화면에 표시
    }
}
```
- **Window**: `isOpen()`, `close()`, `beginFrame()`, `endFrame()`, `setFrameLimit(fps)`, `input()`, `setTitle`, `setFullscreen(b)`, `isFullscreen()`, `width()`, `height()`, `saveScreenshot(path)`. 그리기: `clear`, `drawLine`, `drawRect`, `fillRect`, `fillRects`, `fillCircle`, `draw(texture, position)`, `draw(texture, source, target)`, `draw(texture, source, target, degrees, tint)`, `drawText(text, position, scale, color)`(내장 글꼴, ASCII만), `drawText(font, text, position, color)`.
- **Input**: `isDown`/`isPressed`/`isReleased(Key)`, `mousePosition()`, `isMouseDown`/`isMousePressed(MouseButton)`, `wheel()`, `hasGamepad()`, `gamepadAxis(GamepadAxis)`, `isGamepadDown(GamepadButton)`. `Pressed`와 `Released`는 눌리거나 떼어진 그 프레임에서만 참이다.
- **Texture**: `load(path)`(PNG, BMP), `fromPixels(width, height, rgba)`, `width()`, `height()`, `setSmooth(b)`. `clone()`은 같은 그림을 가리킨다.
- **Font**: `load(path, size)`(TrueType, OpenType), `render(text)`. **Sound**: `load(path)`(WAV), `play()`(장치가 없으면 `false`), `stop()`, `setVolume(v)`.
- **창(도구용)**: `new Window(title, w, h, true)`는 크기를 바꿀 수 있는 창, `Window.hidden(w, h)`는 보이지 않는 창이다. `readPixels()`, `setClip(rect)`/`clearClip()`, `setCursor(Cursor)`, `clipboard()`/`setClipboard(text)`, `startTextInput(area)`/`stopTextInput()`, `waitForInput(ms)`, `keepOpen()`, `setSize`, `setMinimumSize`.
- **글자 입력**: `startTextInput` 뒤에 `input.typedText()`(이 프레임에 입력된 글자)와 `composingText()`(조합 중인 한글 등)를 쓴다. `isTyped(Key)`는 누르고 있으면 반복된다. `isMouseReleased`, `clickCount()`, `mouseMovement()`.
- **그림에 그리기**: `Texture.canvas(w, h)`를 만들고 `drawInto(canvas)`와 `drawIntoWindow()` 사이에 그린다. `pixels()`, `update(rgba)`, `save(path)`.
- **시스템 글꼴**: `Font.system(size)`(한글 포함), `Font.monospace(size)`, `withSize(size)`, `measure(text)`, `Font.load(path, size, fallback)`.
- **Vec2**, **Rect**, **Color**: 구조체. JSON으로 저장하고 읽을 수 있다 (10.8). 창과 입력은 메인 스레드에서만 쓴다.
- 3D용 벡터·행렬 타입은 없다. 행렬 계산은 `math.linear`(14.4)를 쓴다.

### 14.19 `game.world`: 탑다운 게임 엔진
JSON 파일로 기술한 월드를 읽어 실행한다. 게임 에디터(`game-editor/`)가 같은 파일을 만든다.
```
project.json                              이름, 시작 월드, 플레이어, 블록 크기
entities/slime.json   entities/Slime.l2   EntityDef,  class Slime extends EntityScript
items/potion.json     items/Potion.l2     ItemDef,    class Potion extends ItemScript
blocks/chest.json     blocks/Chest.l2     BlockDef,   class Chest extends BlockScript
worlds/village.json   worlds/Village.l2   WorldDef,   class Village extends WorldScript
attacks/slash.json                        AttackDef   엔티티와 아이템(무기)이 이름으로 쓰는 공격
effects/poison.json                       EffectDef   공격이 남기는 상태이상
textures/*.png        main.l2             스크립트를 등록하는 엔트리 파일 (에디터가 만든다)
```
```
public class Slime extends EntityScript {
    @Override
    public function void define(*EntityDef def) { def.texture = "textures/slime.png" }
    @Override
    public function void update(*World world, *Entity self, Float32 dt) {
        world.moveTowards(self, world.playerPosition(), self.speed * dt)
    }
}
```
- **정의와 상태**: `*Def`는 파일에서 읽어 실행 중에 바뀌지 않는다. 바뀌는 값은 `Entity`, `WorldState`(엔티티, 떨어진 아이템, 바뀐 블록, 실행된 트리거), `PhaseState`, `GameState`(플래그, 다녀온 월드), `SettingState`다. 월드를 떠나면 `WorldState`가 `GameState.worlds`에 남고, 돌아오면 그대로 이어진다.
- **스크립트**: 필요한 메서드만 재정의한다. 객체 하나가 그 종류의 모든 엔티티에 쓰이므로 엔티티마다 다른 값은 `self.props`에 둔다.
  - `EntityScript`: `define`, `spawned`, `update`, `interact`, `touch`, `hit`(자기 공격이 맞았다), `animationEvent`, `damaged`, `died`
  - `ItemScript`: `define`, `use`, `useOn`, `useOnBlock`, `pickedUp`
  - `BlockScript`: `define`, `interact`, `stepped`
  - `WorldScript`: `started`, `update`, `entityDied`, `phaseChanged`, `action`
- **World**: 다른 엔티티는 ID로 다룬다. `entity(id)`(`*Entity`), `has`, `find(type)`, `nearest`, `entitiesIn(rect)`, `player()`, `spawn`, `remove`, `damage(id, amount, by)`, `move(self, step)`, `moveTowards`, `block`, `setBlock`, `blockData`, `isSolid`, `dropItem`, `say`, `flag`/`setFlag`, `phase`/`setPhase`, `travel`, `isDown`/`isPressed`, `moveInput()`, `random()`, `log`. 전투: `attack(self, id)`, `attackAt(self, id, target)`, `attackOf(self)`, `canAttack`, `shoot(id, from, direction, by)`, `addEffect`/`removeEffect(id, effect)`, `popup`.
- 스크립트가 도는 동안 `self`는 월드에서 빠져 있어 `world.has(self.id)`는 `false`다. `damage`와 `remove`는 스크립트가 끝난 뒤 적용되므로 `self`에도 쓸 수 있다.
- **공격**(`AttackDef`): 준비(`windup`) → 판정(`active`) → 마무리(`recovery`) → 재사용 대기(`cooldown`) 순서로 진행한다. `world.attack(self, world.attackOf(self))`는 손에 든 아이템의 `attack`, 없으면 엔티티의 첫 `attacks`를 쓰고, 지금 할 수 없으면 `false`를 돌려준다.
  - `MELEE`는 공격자에서 `reach`만큼 떨어진 `width` x `depth` 상자에 든 엔티티를 타격마다 한 번 맞힌다. `PROJECTILE`은 `shots`개를 `spread`도 간격으로 쏘고 `ammo` 아이템을 하나 쓴다. 투사체는 막힌 블록에서 사라지며(`low` 블록은 지나간다), `pierce`개까지 관통한다.
  - 피해 = (`damage` + 공격자의 `power`) x 치명타(`critChance`, `critFactor`) - 맞은 쪽의 `defense`, 최소 1. 맞으면 `knockback`만큼 밀려나고 `safeTime` 동안 다시 맞지 않는다. `hitsOwnType`이 아니면 같은 종류끼리는 맞지 않는다. `world.damage()`도 방어력의 영향을 받는다.
  - 공격하는 동안 `move`는 `moveFactor`만큼만 움직이고 방향은 바뀌지 않는다.
- **상태이상**(`EffectDef`): `duration` 동안 `interval`마다 `damage`(방어력과 무적 시간을 무시하며 음수면 회복), 속도 배율, 공격력·방어력 증감, `stun`(스크립트의 `update`를 부르지 않는다). 다시 걸리면 시간이 처음부터 시작하고 `maxStacks`까지 중첩된다. 지속 피해의 `damaged`는 `by`가 0이다.
- **클립**(`EntityDef.clips`): 이름 있는 애니메이션. 프레임마다 그림 번호(`column`), 시간, 이벤트가 있다. 엔진이 `idle`, `walk`, `attack`(또는 공격의 `clip`), `hurt`, `die`를 알아서 재생하고, 그 밖의 것은 `self.play(name)`으로 재생한다. 클립이 없으면 `frames`가 걸을 때 차례로 보인다. 공격 클립에 이벤트 `hit`이 있으면 `windup` 대신 그 프레임에서 타격한다(여러 번이면 여러 번). 다른 이름은 `animationEvent`가 받는다. `offset`은 발 아래까지 그려진 그림을 내린다.
- **트리거**: 이벤트(`ENTER`, `LEAVE`, `INTERACT`, `START`, `ENTITY_DIED`, `PHASE`)가 일어나고 조건이 모두 맞으면 동작들을 실행한다. 복잡한 일은 동작 `SCRIPT`로 `WorldScript.action(name)`을 부른다.
- **실행**: `language-2 run main.l2`(프로젝트 폴더에서). 방향키·WASD 이동, E 상호작용, 숫자 키로 고르고 F 사용, F5 저장, F9 불러오기, F11 전체 화면. `--world`, `--at x y`로 시작 위치를 정한다.

---

## 15. 컴파일러 아키텍처

### 15.1 파이프라인
```
소스 → 렉서 → 파서 → AST → 이름 해석 → 타입 검사 → 소유권/빌림 검사
                                                         │
                     ┌───────────────────────────────────┼──────────────────────┐
                     ▼                                   ▼                      ▼
           트리 워킹 인터프리터                바이트코드 컴파일러 + VM     LLVM IR 생성 → 네이티브
```
- 프론트엔드(렉서~소유권 검사)는 세 백엔드가 공유한다.
- 선언 수집 단계를 먼저 수행하여 순환 import와 대괄호 구분(타입 인자/인덱싱)을 처리한다.
- 제네릭은 프론트엔드 이후 단형화하여 각 백엔드에 전달한다.
- 네이티브 백엔드는 `Target`의 모든 플랫폼에 대해 LLVM 크로스 컴파일과 lld 링크를 수행한다.

### 15.2 구현 순서
1. 핵심 기능만으로 프론트엔드 + 트리 워킹 인터프리터 (기준 구현)
2. 바이트코드 컴파일러 + VM
3. LLVM 기반 네이티브 컴파일러 (단일 타깃 → 크로스 컴파일)
4. 기능 확장 (클래스, 제네릭, Dictionary 타입 검사, 메모리 모델 고급 기능 등)

### 15.3 테스트
- 차분 테스트: 동일한 테스트 프로그램을 세 백엔드로 실행하여 출력이 일치하는지 검증한다.
- 트리 워킹 인터프리터를 기준 정답으로 사용한다.
- manual 모드의 잘못된 메모리 접근은 백엔드별 결과가 다를 수 있으므로 차분 테스트 대상에서 제외한다.

### 15.4 에디터 도구 (언어 서버)
`language-2 lsp`는 표준 입출력으로 Language Server Protocol을 말하는 언어 서버다. 컴파일러와 같은 프론트엔드로 파일을 분석한다.

| 기능 | 내용 |
| ---- | ---- |
| 진단 | 문법, 타입, 소유권 오류와 경고. 입력이 잠시 멈추면 갱신한다. 열린 파일의 저장하지 않은 내용도 반영한다 |
| 호버 | 이름의 선언(타입, 시그니처, 접근 제어자)과 문서 주석 |
| 정의로 이동 | 지역 변수, 매개변수, 필드, 메서드, 함수, 생성자, 클래스, 인터페이스, 모듈. 표준 라이브러리는 읽기 전용 사본을 연다 |
| 자동완성 | 그 자리에서 쓸 수 있는 이름을 필요한 타입에 맞는 순서로 보인다 (아래). `.` 뒤 멤버(필드, 메서드, 내장 메서드, 정적 멤버, 모듈의 함수와 타입, 패키지의 타입), 범위 안의 이름(지역 변수, 멤버, 함수, 모듈, 타입, 키워드), 타입 위치의 타입, `new` 뒤 클래스, `using` 경로, `@` 지시자 |
| 린트 | 컴파일은 되지만 의도와 다를 만한 코드. 규칙은 아래 표 |
| 이름의 색 | 이름이 무엇을 가리키는지(매개변수, 필드, 메서드, 타입, 모듈)에 따른 색 (`textDocument/semanticTokens/full`) |
| 시그니처 도움말 | 호출 중인 함수, 메서드, 생성자, 내장 메서드의 오버로드와 현재 인자 |
| 문서 기호 | 클래스(필드, 생성자, 메서드), 인터페이스, 함수의 개요 |
| 참조 찾기 | 선언을 가리키는 모든 이름. 지역 변수는 그 파일에서, 그 밖의 기호는 워크스페이스의 모든 `.l2` 파일에서 찾는다. 클래스는 생성자와 `new`도 포함한다. 커서가 있는 기호의 같은 파일 안 위치를 강조한다 |
| 이름 바꾸기 | 참조 찾기로 찾은 모든 곳을 바꾼다. 키워드나 잘못된 이름, 내장 멤버와 타입, 표준 라이브러리 선언, 모듈 파일 이름과 같은 타입(바꾸면 `using` 경로가 깨진다)은 거부한다 |

- **자동완성의 타입 비교**: 커서 자리에 필요한 타입(선언의 타입, 매개변수, 반환 타입, 조건의 `Boolean`, 연산자 반대쪽의 타입, `for`의 컬렉션)을 구해 후보의 타입과 비교한다. 같은 타입, 암시적으로 바뀌는 타입(4.11), 알 수 없음, 맞지 않음의 순서로 정렬한다. 맞지 않는 후보도 그 멤버가 맞을 수 있으므로 뒤에 남긴다. 오버로드가 여럿이면 앞의 인자와 맞는 것들의 매개변수 타입을 모두 받아들인다. 인자가 모자란 호출에서도 동작한다. enum이 필요하면 그 값들을, 클래스가 필요하면 `new C`를, `*T`가 필요하면 `*x`를 넣어 준다. 항목의 `data`에는 `value`(타입)와 `fit`(`exact`, `converts`, `mismatch`)이, 목록에는 `needs`(필요한 타입)가 있다.
- **자동완성의 유효한 이름**: 아직 선언되지 않은 지역 변수, 접근할 수 없는 멤버, 이미 이동했거나 할당되지 않은 변수(프로그램의 다른 곳에 오류가 없을 때), 그 자리에 올 수 없는 키워드는 보이지 않는다. `new` 뒤에는 만들 수 있는 클래스만, `catch (` 뒤에는 예외만, `implements` 뒤에는 인터페이스만 나온다.
- **메모리 방식**: 모듈 파일은 자신을 쓰는 엔트리 파일의 `MemoryManagement`에 따라 검사한다.
- **문서 주석**: 선언 바로 위의 `//` 주석 줄들이다. 어노테이션 줄(`@Override`)은 건너뛴다. 4칸 들여쓴 줄은 코드 예시로 보이고, `// ----` 같은 구분선은 포함하지 않는다. 주석이 없는 모듈의 주 클래스(파일 이름과 같은 클래스)는 파일 머리 주석을 쓴다.
- **파일의 위치**: `main`이 있는 파일은 엔트리 파일이다. 그 밖의 파일은 패키지의 모듈이다. 패키지는 가장 가까운 상위의 엔트리 파일 디렉터리에서부터의 상대 경로로 정한다 (`app/geo/Shape.l2`는 `app/`에 엔트리 파일이 있으면 `geo.Shape`). 같은 패키지의 다른 모듈은 `using` 없이 보인다. 표준 라이브러리 소스와 prelude는 경로로 알아본다.
- **오류 복구**: 서버의 파서는 잘못된 문장, 멤버, 항목을 보고하고 건너뛰어 파일 전체를 분석한다. 렉서 오류가 난 줄은 비우고 다시 분석한다. 컴파일러는 지금처럼 첫 구문 오류에서 멈춘다.
- **사용되지 않은 제네릭**: 프로그램이 인스턴스화하지 않는 제네릭 클래스와 함수는 예시 타입 인자(기본값, 아니면 경계를 만족하는 타입)로 검사해 호버와 자동완성을 제공한다. 결과가 타입 인자에 따라 달라지므로 진단은 내지 않는다.
- **내장 멤버**: String, 숫자, 배열, Dictionary, stdio의 내장 멤버 설명은 `crates/l2/src/ide/builtins.rs`의 표에 있다. 내장 멤버를 추가하거나 바꾸면 표도 함께 고친다.

린트 규칙은 다음과 같다. 이름에 관한 규칙(`unused-*`, `*-import`)은 오류가 없는 파일에만 적용한다. 줄 끝이나 바로 윗줄의 `// lint: ignore` 또는 `// lint: ignore 규칙`으로 끈다. 명령줄에서는 `language-2 lint <파일 또는 폴더>`로 검사하고, 찾은 것이 있으면 종료 코드는 1이다.

| 규칙 | 찾는 것 |
| ---- | ---- |
| `unused-import`, `duplicate-import` | 쓰지 않거나 두 번 쓴 `using` |
| `unused-variable` | 읽지 않는 지역 변수. 이름이 `_`로 시작하거나, 해제될 때 하는 일(`drop()`)이 있는 값은 제외한다 |
| `unused-private`, `unused-function` | 쓰지 않는 `private` 필드와 메서드, 엔트리 파일에서 부르지 않는 함수 |
| `unreachable-code` | `return`, `throw`, `break`, `continue` 뒤의 코드 |
| `constant-condition`, `boolean-literal-compare`, `self-compare` | 늘 같은 조건, `true`/`false`와의 비교, 같은 식끼리의 비교 |
| `self-assign`, `division-by-zero` | 자기 자신 대입, 리터럴 0으로 나누기 |
| `empty-block`, `empty-catch` | 빈 블록과 `catch`. 이유를 적은 주석이 있으면 제외한다 |
| `naming` | 타입은 대문자로, 변수와 함수는 소문자로 시작 |

### 15.5 바이트코드 디버거
`language-2 dap`은 표준 입출력으로 Debug Adapter Protocol을 말하는 디버거다. 프로그램은 바이트코드 VM에서, 별도 프로세스로 실행한다. 그래서 프로그램의 표준 입출력은 프로토콜과 섞이지 않는다. 두 프로세스는 `127.0.0.1`의 소켓으로 이야기하고, 어댑터가 만든 암호로 서로를 확인한다.

- **멈추는 곳**: 문장의 시작(반복문은 조건도 포함)이다. 코드가 없는 줄의 중단점은 다음에 코드가 있는 줄로 옮긴다. 중단점에는 조건과, 멈추지 않고 출력할 글(`i = {i}`)을 붙일 수 있다.
- **단계 실행**: 다음 줄, 안으로, 밖으로, 그리고 바이트코드 명령 하나(`granularity: "instruction"`). 표준 라이브러리 안에서는 중단점이 있을 때만 멈춘다.
- **예외**: 잡히지 않는 예외(기본값) 또는 모든 예외에서, 스택을 풀기 전에 던져진 자리에서 멈춘다.
- **값 보기**: 프레임마다 지금 보이는 지역 변수, 정적 필드, 피연산자 스택. 식 계산은 이름, 필드, 인덱스, 연산자, 객체의 메서드와 몇 가지 내장 메서드(`length`, `isEmpty`, `toString`, `equals`, `contains`)를 지원한다. 변수의 값을 바꾸는 기능은 없다.
- **스레드**: 스레드마다 따로 멈추고 나아간다. 멈춘 스레드의 값만 볼 수 있다. 일시정지는 스레드가 다음 명령을 실행할 때 일어나므로, 입력이나 잠금을 기다리는 동안에는 늦어진다.
- **추가 요청**: `l2/bytecode {frameId}`(명령, 예외 처리 구간, 피연산자 스택), `l2/setInstructionBreakpoints {breakpoints: [{chunk, pc}]}`, `l2/input {text}`(프로그램의 표준 입력).
- 디버그하지 않는 실행은 이 검사를 하지 않는 별도의 VM 루프를 쓴다.

---

## 16. 추후 작업

| #    | 항목                                | 비고                                      |
| ---- | ----------------------------------- | ----------------------------------------- |
| 1    | 라이브러리 및 패키지 시스템         | 패키지·import·이름 해석(14.1, 14.3), `math.linear`(14.4) 완료. 외부 라이브러리 배포는 미정 |
| 2    | 공유 소유권 타입 `Shared[T]`        | 완료 (14.17)                              |
| 3    | Dictionary 키로 사용할 수 있는 타입 | 완료 (4.6)                                |
| 4    | 표준 라이브러리 전반                | 입출력, 네트워크, 시간(IANA 시간대), 암호화, 컬렉션, JSON(객체 포함), 정규식, 수학 함수 완료(10.8, 12.3, 14.5~14.15). 남은 것: 압축 |
| 5    | 사용자 정의 `Numeric` 타입           | 연산자 오버로딩한 클래스(복소수 등)를 `Tensor` 요소로 |
| 6    | 멀티스레딩                          | 스레드, `Promise`, 채널, 뮤텍스, 원자 정수 완료(9.9, 14.16). 남은 것: 스레드 풀, 비동기 I/O, 정적 필드 규칙의 컴파일 시 검사 |
| 7    | FFI와 `sys.win32`                   | C 함수 호출 완료(17장). 남은 것: 운영체제 API 라이브러리, 가변 인자 함수, C 쪽에서 나중에 부르는 콜백 |
| 8    | 공유 런타임 ABI 버전 검사            | 같은 SDK 버전 안에서 런타임과 실행 파일의 빌드가 다를 때 감지 |
| 9    | `game`의 3D                          | SDL_GPU, 4x4 변환, 사원수                 |

---

## 17. C 함수 호출 (FFI)

```
using ffi.*

@link("SDL3")                                    // 또는 @link(windows="a", linux="b", mac="c")
extern "C" {
    struct SDL_Window                            // 본문 없음: 내용을 모르는 타입
    struct Point { Int32 x, Int32 y }            // C와 같은 메모리 배치

    function Pointer[SDL_Window]? SDL_CreateWindow(&String title, Int32 w, Int32 h, UInt64 flags)
    function Boolean SDL_GetWindowSize(Pointer[SDL_Window] window, *Int32 w, *Int32 h)
}
```
- `@link`는 라이브러리 이름이다. 실행 파일 옆, 시스템 경로 순으로 찾으며(`SDL3` → `libSDL3.so`, `libSDL3.so.0`, `SDL3.dll`, `libSDL3.dylib`), 첫 호출 때 불러온다. 라이브러리나 함수가 없으면 `IllegalStateException`. `@link`가 없으면 C 표준 라이브러리에서 찾는다.
- `extern` 함수는 그 모듈의 함수로 등록된다. 본문, 오버로딩, 타입 매개변수를 가질 수 없다. 세 백엔드에서 모두 쓸 수 있다.

| 매개변수                | C 타입            | 설명                                             |
| ----------------------- | ----------------- | ------------------------------------------------ |
| 숫자, `Boolean`, enum   | 같은 크기의 타입  | `Boolean`은 1바이트                              |
| `CLong`, `CULong`, `CSize` | `long`, `unsigned long`, `size_t` | `Int64`/`UInt64`로 쓴다. 크기가 플랫폼마다 다르며 `extern` 안에서만 쓰는 이름 |
| `&String`, `String?`    | `const char*`     | 호출 동안만 유효한 UTF-8 사본. NUL 문자가 들어 있으면 `IllegalArgumentException` |
| 구조체                  | 값으로 전달       |                                                  |
| `&T`, `*T`              | `const T*`, `T*`  | 숫자나 구조체. `*T`는 호출 뒤 값이 되돌아온다    |
| `&T[]`, `*T[]`          | `const T*`, `T*`  | 호출 동안만 유효. `&UInt8[]`만 복사 없이 넘긴다  |
| `Pointer[T]`, `Pointer[T]?` | `T*`          | `null`은 NULL                                    |
| `Function[(...), R]`    | 함수 포인터       | 아래 참고                                        |

- 결과 타입: 숫자, `Boolean`, 구조체, `Pointer[T]`, `String`(C 문자열을 복사한다), `void`. NULL이 올 수 있으면 `?`를 붙인다. 붙이지 않았는데 NULL이 오면 `NullPointerException`. C에서 받는 값에는 enum을 쓸 수 없다 (정수로 받아 `fromValue`를 쓴다).
- **콜백**: C 함수가 끝나기 전에 같은 스레드에서 불리는 것만 지원한다. 콜백에서 던진 예외는 C 함수가 끝난 뒤 다시 던져진다. 다른 스레드에서 불리면 경고를 출력하고 무시한다.
- **`ffi.Pointer[T]`**: 주소를 담은 구조체. `Pointer(address)`, `Pointer[T].allocate(count)`, `free()`, `read()`, `write(v)`, `offset(n)`(T 크기 단위), `readString()`, `readBytes(n)`, `writeBytes(b)`, `toAddress()`, `elementSize()`.
- **안전성**: 선언이 실제 C 함수와 다르거나 잘못된 주소를 쓰면 프로그램이 비정상 종료하거나 메모리가 망가진다. 언어가 막아 주지 않는다.
- 구현 노트: libffi로 호출한다. 인자는 호출할 때마다 C 배치로 옮겨지므로, 작은 호출을 아주 많이 하는 것보다 배열로 묶어 넘기는 편이 빠르다.
