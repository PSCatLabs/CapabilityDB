// A plain text filter over the list on the page. Nothing is sent anywhere.
const form = document.getElementById("filter");
const count = document.getElementById("count");
const shelves = [...document.querySelectorAll(".shelf")].map((shelf) => ({
  shelf,
  id: shelf.dataset.collection,
  items: [...shelf.querySelectorAll(".cards > li")].map((li) => ({
    li,
    kind: li.dataset.kind,
    text: li.textContent.toLowerCase(),
  })),
}));

function apply() {
  const words = form.elements.text.value.toLowerCase().split(/\s+/).filter(Boolean);
  const collection = form.elements.collection.value;
  const kind = form.elements.kind.value;
  let shown = 0;
  let total = 0;
  for (const { shelf, id, items } of shelves) {
    let here = 0;
    for (const item of items) {
      const fits =
        (!collection || collection === id) &&
        (!kind || kind === item.kind) &&
        words.every((word) => item.text.includes(word));
      item.li.hidden = !fits;
      here += fits;
    }
    shelf.hidden = !here;
    shown += here;
    total += items.length;
  }
  count.textContent = shown ? `${shown} of ${total}` : "None has all of these words";
}

form.addEventListener("input", apply);
form.addEventListener("submit", (event) => event.preventDefault());
form.hidden = false;
apply(); // the browser may have kept the last text
