import Std

namespace ColorBound

private theorem length_le_of_nodup_subset {colors palette : List Nat}
    (distinct : colors.Nodup) (cover : colors ⊆ palette) :
    colors.length ≤ palette.length := by
  induction colors generalizing palette with
  | nil => simp
  | cons head tail ih =>
    obtain ⟨fresh, tailDistinct⟩ := List.nodup_cons.mp distinct
    have present : head ∈ palette := cover (by simp)
    have tailCover : tail ⊆ palette.erase head := by
      intro c hc
      have different : c ≠ head := by
        intro eq
        exact fresh (eq ▸ hc)
      exact (List.mem_erase_of_ne different).mpr (cover (by simp [hc]))
    have tailBound := ih tailDistinct tailCover
    have erased := List.length_erase_of_mem present
    have positive := List.length_pos_of_mem present
    simp only [List.length_cons]
    omega

/-- A clique has size at most the palette size when its adjacent vertices have distinct colors. -/
theorem clique_le_palette (vertices palette : List Nat) (color : Nat → Nat)
    (proper : vertices.Pairwise (fun u v => color u ≠ color v))
    (usesPalette : ∀ v ∈ vertices, color v ∈ palette) :
    vertices.length ≤ palette.length := by
  have different : (vertices.map color).Nodup := List.pairwise_map.mpr proper
  have cover : vertices.map color ⊆ palette := by
    intro c h
    obtain ⟨v, hv, rfl⟩ := List.mem_map.mp h
    exact usesPalette v hv
  simpa using length_le_of_nodup_subset different cover

#print axioms clique_le_palette

end ColorBound
