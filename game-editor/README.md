# 게임 에디터

language-2로 만든 탑다운 게임 에디터입니다. 저장소 폴더에서 실행합니다. 빈 폴더를 주면 새 프로젝트가 됩니다.

```bash
./target/release/language-2 run --backend bytecode game-editor/Editor.l2 examples/topdown
```

## 화면

| 위치 | 내용 |
| --- | --- |
| 상단 좌측 | 맵 편집. **플레이(F5)**하면 같은 자리에서 게임이 실행된다. "여기서"를 켜고 맵을 클릭하면 그 자리에서 시작한다 |
| 우측 | **기본값**(값 트리), **코드**(스크립트), **현재 값**(플레이 중인 값과 변경 기록, 직접 바꿀 수도 있다) |
| 하단 | **파일**, **객체**(정의), **계층**(월드 안의 것), **콘솔**. 그리드 / 트리 / 리스트로 보고, 왼쪽에는 늘 전체 트리가 있다 |

- 더블클릭: 폴더면 들어가고, 하나의 항목이면 편집기가 열린다. 우클릭: 열기, 이름 바꾸기, 이동, 복제, 삭제.
- 객체를 맵으로 끌어다 놓으면 배치된다. 파일은 폴더로 끌어 옮긴다.
- 삭제한 파일은 프로젝트의 `.trash` 폴더로 간다. 월드 안의 것은 Ctrl+Z로 되돌린다.
- 플레이를 시작하면 모든 변경이 저장된다.

| 키 | 동작 |
| --- | --- |
| F5 / F6 / F10 | 플레이·멈춤 / 일시정지 / 한 프레임 |
| 1 ~ 8 | 선택, 붓, 사각형, 채우기, 지우개, 스포이트, 충돌, 트리거 |
| 휠, 가운데 버튼, Space+드래그 | 확대, 이동 |
| Alt | 격자에 맞추지 않고 옮기기 |
| Ctrl+S, Ctrl+Z, Ctrl+Shift+Z, Ctrl+D, Delete | 저장, 실행 취소, 다시, 복제, 삭제 |

## 코드 편집기 (`CodeEditor.l2`)

자동완성(타입 표시), 매개변수 안내, 오류 밑줄, 호버 설명, 정의로 이동(F12, Ctrl+클릭), 찾기(Ctrl+F), 주석(Ctrl+/), 줄 복제(Ctrl+D). `world.spawn("` 처럼 문자열 안에서는 프로젝트의 엔티티, 아이템, 블록, 월드, 텍스처 이름이 나온다. 클래스 안에서 `update`처럼 치면 재정의할 메서드 전체가 들어간다.

## 이미지 편집기 (`ImageEditor.l2`)

펜(B), 지우개(E), 색 복사(I 또는 우클릭), 채우기(G), 선(L), 사각형(R), 밀기(M, 방향키), 좌우(H)·상하(V) 뒤집기, 회전, 크기 바꾸기, 폴더의 이전·다음 이미지(Page Up/Down), 프레임 미리보기.

## 에디터 없이 작업하기 (에이전트, 다른 편집기)

프로젝트는 보통 파일이다. 형식은 사양서 14.19에 있다. 에디터가 켜져 있으면 밖에서 바뀐 파일을 1초 안에 읽는다.

1. `entities/ghost.json`을 만든다. 빠진 필드는 기본값이 된다.
2. 필요하면 `entities/Ghost.l2`에 `public class Ghost extends EntityScript`를 쓴다. ID `fire_ball`의 클래스는 `FireBall`이다.
3. `main.l2`는 에디터가 다시 만든다. 에디터를 켜지 않았다면 `using entities.Ghost as entity_Ghost`와 `game.entity("ghost", new entity_Ghost())`를 직접 더한다.
4. 프로젝트 폴더에서 `language-2 check main.l2`로 검사하고, `language-2 run --backend bytecode main.l2 --world village`로 실행한다.

## 구조

| 파일 | 내용 |
| --- | --- |
| `app/Ui.l2`, `Theme.l2` | 버튼, 입력창, 메뉴, 대화상자 |
| `app/Project.l2`, `Node.l2`, `Packets.l2` | 프로젝트 파일, 실행 취소, 외부 변경 감지 |
| `app/App.l2`, `MapView.l2`, `PlayView.l2`, `Browser.l2`, `Inspector.l2`, `Form.l2` | 주 창의 각 부분 |
| `app/CodeView.l2`, `Language.l2`, `Syntax.l2` | 코드 편집기와 언어 서버 연결 |
| `app/PixelView.l2` | 이미지 편집 |
| `app/Replay.l2` | 녹화한 입력 재생 (`--replay 파일`, 테스트용) |

게임은 별도 프로세스에서 보이지 않는 창에 그려지고, 에디터는 그 그림을 받아 보여 준다(`game.world.EditorLink`). 그래서 스크립트가 멈추거나 오류로 끝나도 에디터는 영향을 받지 않는다.
