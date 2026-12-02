import { useCallback, useLayoutEffect, useState } from "react";

function scrollParentOf(element: HTMLElement): HTMLElement | null {
  let node = element.parentElement;
  while (node) {
    const overflow = getComputedStyle(node).overflowY;
    if (overflow === "auto" || overflow === "scroll") return node;
    node = node.parentElement;
  }
  return null;
}

/**
 * Hauteur qui fait tenir l'élément dans la zone visible, sans défilement :
 * du haut de l'élément au bas de la zone qui défile, moins les marges intérieures
 * des conteneurs (barre du bas du mode téléphone comprise) et `below` pixels
 * gardés pour ce qui suit l'élément. Renvoie la hauteur et la ref à poser.
 */
export function useFitHeight(below: number, min = 300): [number, (element: HTMLElement | null) => void] {
  const [element, setElement] = useState<HTMLElement | null>(null);
  const [height, setHeight] = useState(min);
  const ref = useCallback((node: HTMLElement | null) => setElement(node), []);

  useLayoutEffect(() => {
    if (!element) return;
    const parent = scrollParentOf(element);

    const measure = () => {
      const top = element.getBoundingClientRect().top + (parent ? parent.scrollTop : window.scrollY);
      const bottom = parent ? parent.getBoundingClientRect().top + parent.clientHeight : window.innerHeight;
      let padding = 0;
      for (let node = element.parentElement; node; node = node.parentElement) {
        const style = getComputedStyle(node);
        padding += parseFloat(style.paddingBottom) || 0;
        if (node === parent) break;
        padding += parseFloat(style.borderBottomWidth) || 0;
      }
      setHeight(Math.max(min, Math.floor(bottom - top - padding - below)));
    };

    measure();
    window.addEventListener("resize", measure);
    // Ce qui est au-dessus peut changer de taille (chargement, retour à la ligne)
    const observer = new ResizeObserver(measure);
    if (parent) {
      observer.observe(parent);
      if (parent.firstElementChild) observer.observe(parent.firstElementChild);
    }
    return () => {
      window.removeEventListener("resize", measure);
      observer.disconnect();
    };
  }, [element, below, min]);

  return [height, ref];
}
