const translations = {
  ko: {
    text: {
      brand: "JIMAO 지휘본부",
      navigation: "주 메뉴",
      language: "언어",
      command: "지휘본부",
      multiplayer: "JOL 멀티플레이",
      operations: "작전 자료",
      preview: "미리보기",
      strategy: "실시간 전략",
      summary: "병력을 편성하고, 전장을 선택하라.",
      quickMatch: "빠른 대전",
      roomList: "방 목록",
      front: "북부 전선",
      base: "노스리지 기지",
      recon: "전장 정찰",
      reconSummary: "전장 지형과 주요 경로",
      skirmish: "스커미시",
      skirmishSummary: "인공지능 상대와 연습",
      briefing: "작전 브리핑",
      briefingSummary: "노스리지 기지 작전 개요",
      close: "닫기",
    },
    panels: {
      match: {
        summary: "온라인 대전의 시작 화면입니다. 미리보기에서는 대전 검색이 실행되지 않습니다.",
        items: [["대전 유형", "일대일"], ["예시 전장", "노스리지"]],
      },
      rooms: {
        summary: "JOL 로비의 방 정보 예시입니다.",
        items: [["노스리지", "일대일 · 1/2명"], ["동부 관문", "팀전 · 3/4명"]],
      },
      map: {
        summary: "노스리지는 중앙 협곡과 숲길이 양 진영을 잇는 산악 전장입니다.",
        items: [["지형", "산악"], ["주요 경로", "중앙 협곡, 북쪽 숲길"]],
      },
      training: {
        summary: "전장을 골라 인공지능 상대와 교전하는 연습 모드입니다.",
        items: [["연습 상대", "인공지능"], ["예시 전장", "노스리지"]],
      },
      briefing: {
        summary: "북부 전선의 수송 거점인 노스리지 기지에서 다음 작전을 준비합니다.",
        items: [["구역", "북부 전선"], ["거점", "노스리지 기지"]],
      },
    },
  },
  en: {
    text: {
      brand: "JIMAO Command Center",
      navigation: "Main menu",
      language: "Language",
      command: "Command Center",
      multiplayer: "JOL Multiplayer",
      operations: "Operations",
      preview: "Preview",
      strategy: "Real-time strategy",
      summary: "Assemble your forces. Choose your battlefield.",
      quickMatch: "Quick Match",
      roomList: "Room List",
      front: "Northern Front",
      base: "Northridge Base",
      recon: "Battlefield Recon",
      reconSummary: "Terrain and key routes",
      skirmish: "Skirmish",
      skirmishSummary: "Practice against AI opponents",
      briefing: "Operation Briefing",
      briefingSummary: "Northridge Base mission overview",
      close: "Close",
    },
    panels: {
      match: {
        summary: "This is the entry point for online play. Matchmaking is inactive in this preview.",
        items: [["Match type", "1v1"], ["Sample battlefield", "Northridge"]],
      },
      rooms: {
        summary: "Sample rooms from the JOL lobby.",
        items: [["Northridge", "1v1 · 1/2 players"], ["Eastern Gate", "Team match · 3/4 players"]],
      },
      map: {
        summary: "Northridge is a mountain battlefield with two routes between sides: a central gorge and a forest trail.",
        items: [["Terrain", "Mountainous"], ["Key routes", "Central gorge, northern forest trail"]],
      },
      training: {
        summary: "Choose a battlefield and practice against AI opponents.",
        items: [["Opponent", "AI"], ["Sample battlefield", "Northridge"]],
      },
      briefing: {
        summary: "Prepare for the next operation at Northridge Base, a transport hub on the Northern Front.",
        items: [["Sector", "Northern Front"], ["Base", "Northridge Base"]],
      },
    },
  },
};

const panelTitleKeys = {
  match: "quickMatch",
  rooms: "roomList",
  map: "recon",
  training: "skirmish",
  briefing: "briefing",
};
const storageKey = "jimao-lobby-language";
const page = document.documentElement;
const languageSwitch = document.querySelector(".language-switch");
const languageButtons = languageSwitch.querySelectorAll("[data-language]");
const copyNodes = document.querySelectorAll("[data-copy]");
const labelNodes = document.querySelectorAll("[data-copy-label]");
const dialog = document.querySelector(".detail");
const title = dialog.querySelector("#detail-title");
const summary = dialog.querySelector("#detail-summary");
const items = dialog.querySelector(".detail__items");

function readLanguage() {
  try {
    return localStorage.getItem(storageKey) === "en" ? "en" : "ko";
  } catch {
    return "ko";
  }
}

function applyLanguage(language) {
  const { text } = translations[language];
  page.lang = language;
  document.title = `JIMAO — ${text.command}`;

  for (const node of copyNodes) node.textContent = text[node.dataset.copy];
  for (const node of labelNodes) node.setAttribute("aria-label", text[node.dataset.copyLabel]);
  for (const button of languageButtons) {
    const selected = button.dataset.language === language;
    button.setAttribute("aria-pressed", String(selected));
    button.classList.toggle("sprite-button--primary", selected);
  }
}

for (const button of languageButtons) {
  button.addEventListener("click", () => {
    const language = button.dataset.language;
    applyLanguage(language);
    try {
      localStorage.setItem(storageKey, language);
    } catch {
      // 저장을 차단한 환경에서도 열린 페이지에서는 언어를 바꿀 수 있다.
    }
  });
}

applyLanguage(readLanguage());
languageSwitch.hidden = false;

// 예시 상세 창을 열 때 선택한 언어의 문구를 읽는다.
for (const trigger of document.querySelectorAll("[data-panel]")) {
  trigger.addEventListener("click", () => {
    const { text, panels } = translations[page.lang];
    const panelKey = trigger.dataset.panel;
    const panel = panels[panelKey];
    title.textContent = text[panelTitleKeys[panelKey]];
    summary.textContent = panel.summary;
    items.replaceChildren();

    for (const [label, value] of panel.items) {
      const row = document.createElement("div");
      const term = document.createElement("dt");
      const description = document.createElement("dd");
      term.textContent = label;
      description.textContent = value;
      row.append(term, description);
      items.append(row);
    }

    dialog.showModal();
  });
}
