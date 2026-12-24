import { PersonaDetails } from "@web/routes/persona/details";
import { useParams } from "react-router-dom";

/** `/assistants/:personaId/settings`: its threads, instructions, files, tools, and model. */
export default function PersonaPage() {
  const { personaId = "" } = useParams();
  return <PersonaDetails key={personaId} id={personaId} />;
}
